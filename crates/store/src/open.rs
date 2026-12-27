use std::path::Path;
use std::time::Duration;
use std::{fs, io};

use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};

use crate::StoreError;

/// `user_version` holds the number of migrations applied. Never edit a released one.
const MIGRATIONS: &[&str] = &[include_str!("migrations/001_init.sql")];

/// Opens the writing connection: checks the file, applies the settings and migrates.
pub(crate) fn open_writer(path: &Path) -> Result<Connection, StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| io_error(path, source))?;
    }
    if path.try_exists().map_err(|source| io_error(path, source))? {
        check_existing(path)?;
    }
    prepare(path).map_err(|error| explain(path, error))
}

/// Rejects a newer or damaged file before anything can change it.
fn check_existing(path: &Path) -> Result<(), StoreError> {
    let version = match read_version(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        // An interrupted transaction in a rollback journal needs a writer to undo it.
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::ReadOnly) => {
            read_version(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        }
        result => result,
    }
    .map_err(|error| explain(path, error))?;

    let found = usize::try_from(version).map_err(|_| StoreError::Corrupt { path: path.into() })?;
    if found > MIGRATIONS.len() {
        return Err(StoreError::SchemaTooNew {
            found,
            supported: MIGRATIONS.len(),
        });
    }
    Ok(())
}

fn read_version(path: &Path, flags: OpenFlags) -> rusqlite::Result<i64> {
    let connection = Connection::open_with_flags(path, flags)?;
    // Reading the schema detects a damaged file.
    connection.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn prepare(path: &Path) -> rusqlite::Result<Connection> {
    // Without SQLITE_OPEN_URI, a path is never read as a URL with options.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    let mut connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(Duration::from_millis(5000))?;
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

fn explain(path: &Path, error: rusqlite::Error) -> StoreError {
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

fn io_error(path: &Path, source: io::Error) -> StoreError {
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
}
