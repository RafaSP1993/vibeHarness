use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};

use crate::StoreError;

/// `user_version` holds the number of migrations applied. Never edit a released one.
/// Rebuilding a table with foreign keys on deletes its child rows: turn them off first.
/// Do not use deferred foreign keys: one bad job would undo the others in its commit.
pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("migrations/001_init.sql"),
    include_str!("migrations/002_security.sql"),
    include_str!("migrations/003_optional_limits.sql"),
    include_str!("migrations/004_conversations.sql"),
    include_str!("migrations/005_projects.sql"),
    include_str!("migrations/006_search.sql"),
    include_str!("migrations/007_catalog.sql"),
    include_str!("migrations/008_allowed.sql"),
    include_str!("migrations/009_claude.sql"),
    include_str!("migrations/010_openai.sql"),
    include_str!("migrations/011_gemini.sql"),
];

pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
const READERS: usize = 4;

/// Opens the writing connection: checks the file, applies the settings and migrates.
pub(crate) fn open_writer(path: &Path) -> Result<Connection, StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| io_error(path, source))?;
    }
    if file_size(path)? > 0 {
        check_existing(path)?;
    } else if file_size(&wal_path(path))? > 0 {
        // SQLite would delete the WAL, and with it the only copy of the data.
        return Err(StoreError::Corrupt { path: path.into() });
    }
    let connection = prepare(path).map_err(|error| explain(path, error))?;
    let journal: String = connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(|error| explain(path, error))?;
    if journal != "wal" {
        let source = io::Error::other("write-ahead logging is not available here");
        return Err(io_error(path, source));
    }
    Ok(connection)
}

/// Opens the read-only connections.
pub(crate) fn open_readers(path: &Path) -> Result<Vec<Connection>, StoreError> {
    let open = || {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        Ok(connection)
    };
    (0..READERS)
        .map(|_| open().map_err(|error| explain(path, error)))
        .collect()
}

/// Size of a file, or 0 if it does not exist.
pub(crate) fn file_size(path: &Path) -> Result<u64, StoreError> {
    match fs::metadata(path) {
        // A folder is passed on, so that SQLite reports it.
        Ok(metadata) if metadata.is_dir() => Ok(1),
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(io_error(path, error)),
    }
}

fn wal_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}

/// Rejects a newer or damaged file before anything can change it.
pub(crate) fn check_existing(path: &Path) -> Result<(), StoreError> {
    match check_with(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        // An interrupted transaction in a rollback journal needs a writer to undo it.
        Err(StoreError::Sqlite(error))
            if error.sqlite_error_code() == Some(ErrorCode::ReadOnly) =>
        {
            check_with(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        }
        result => result,
    }
}

fn check_with(path: &Path, flags: OpenFlags) -> Result<(), StoreError> {
    let failed = |error| explain(path, error);
    let connection = Connection::open_with_flags(path, flags).map_err(failed)?;
    // The version goes first: an old app may not understand a newer schema.
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(failed)?;
    let found = usize::try_from(version).map_err(|_| StoreError::Corrupt { path: path.into() })?;
    if found > MIGRATIONS.len() {
        return Err(StoreError::SchemaTooNew {
            found,
            supported: MIGRATIONS.len(),
        });
    }
    // Reading the schema detects a damaged file.
    connection
        .query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
        .map_err(failed)
}

fn prepare(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    let mut connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "secure_delete", "ON")?;
    migrate(&mut connection)?;
    Ok(connection)
}

fn migrate(connection: &mut Connection) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let applied: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (version, migration) in (1i64..).zip(MIGRATIONS) {
        if version > applied {
            transaction.execute_batch(migration)?;
            transaction.pragma_update(None, "user_version", version)?;
        }
    }
    transaction.commit()
}

pub(crate) fn explain(path: &Path, error: rusqlite::Error) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => {
            StoreError::Corrupt { path: path.into() }
        }
        Some(ErrorCode::CannotOpen | ErrorCode::SystemIoFailure) => {
            io_error(path, io::Error::other(error))
        }
        _ => StoreError::Sqlite(error),
    }
}

pub(crate) fn io_error(path: &Path, source: io::Error) -> StoreError {
    StoreError::Io {
        path: path.into(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_required_settings() {
        let dir = tempfile::tempdir().unwrap();
        let connection = open_writer(&dir.path().join("app.db")).unwrap();
        let number = |name| -> i64 {
            connection
                .pragma_query_value(None, name, |r| r.get(0))
                .unwrap()
        };
        let journal: String = connection
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();

        assert_eq!(journal, "wal");
        assert_eq!(number("synchronous"), 2);
        assert_eq!(number("foreign_keys"), 1);
        assert_eq!(number("secure_delete"), 1);
        assert_eq!(number("busy_timeout"), 5000);
    }

    #[test]
    fn requires_write_ahead_logging() {
        // An in-memory database cannot use WAL.
        let error = open_writer(Path::new(":memory:")).unwrap_err();
        assert!(matches!(error, StoreError::Io { .. }));
    }
}
