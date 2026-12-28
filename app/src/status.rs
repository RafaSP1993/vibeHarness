use std::fmt::Display;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use store::audit::{self, Integrity};
use store::{Store, StoreError};
use ts_rs::TS;

use crate::log::{self, Level, Value};

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AppStatus {
    pub app_version: String,
    pub sqlite_version: String,
    pub starts: u32,
    /// False if someone changed the audit log outside the app.
    pub audit_intact: bool,
    /// The version with a simulated model.
    pub demo: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

/// The open database, or why it could not be opened.
pub(crate) struct Database {
    path: PathBuf,
    store: Option<Store>,
    status: Result<AppStatus, AppError>,
}

impl Database {
    pub(crate) async fn open(path: &Path) -> Self {
        let failed = |error| AppError::new(&error, path);
        let store = match Store::open(path) {
            Ok(store) => store,
            Err(error) => {
                return Self {
                    path: path.into(),
                    store: None,
                    status: Err(failed(error)),
                };
            }
        };
        let status = check(&store).await.map_err(failed);
        Self {
            path: path.into(),
            store: Some(store),
            status: status.map(|(starts, audit_intact)| AppStatus {
                app_version: env!("CARGO_PKG_VERSION").into(),
                sqlite_version: store::sqlite_version().into(),
                starts,
                audit_intact,
                demo: cfg!(feature = "demo"),
            }),
        }
    }

    /// It is not opened, so that nothing in it changes.
    pub(crate) fn refused(path: &Path, code: &'static str) -> Self {
        let error = AppError {
            code: code.into(),
            message: path.display().to_string(),
            retryable: true,
        };
        Self {
            path: path.into(),
            store: None,
            status: Err(error),
        }
    }

    pub(crate) fn status(&self) -> Result<AppStatus, AppError> {
        self.status.clone()
    }

    /// The store, or why it could not be opened.
    pub(crate) fn store(&self) -> Result<&Store, AppError> {
        match (&self.store, &self.status) {
            (Some(store), _) => Ok(store),
            (None, Err(error)) => Err(error.clone()),
            (None, Ok(_)) => Err(self.failed(&StoreError::Closed)),
        }
    }

    /// Records a failure of the store and prepares it for the UI.
    pub(crate) fn failed(&self, error: &StoreError) -> AppError {
        AppError::new(error, &self.path)
    }

    pub(crate) async fn close(&self) {
        if let Some(store) = &self.store {
            store.close().await;
        }
    }
}

impl AppError {
    /// An answer to the user, not a failure: it is not logged.
    pub(crate) fn refused(code: &'static str, message: &dyn Display) -> Self {
        Self {
            code: code.into(),
            message: message.to_string(),
            retryable: false,
        }
    }

    /// Names the wrong field, never its value: it could be private.
    pub(crate) fn invalid(field: &'static str) -> Self {
        Self::refused("validation_failed", &field)
    }

    pub(crate) fn window(error: &tauri::Error) -> Self {
        log::write(Level::Error, "window_not_opened", &[]);
        Self {
            code: "window_unavailable".into(),
            message: error.to_string(),
            retryable: true,
        }
    }

    fn new(error: &StoreError, path: &Path) -> Self {
        let (code, retryable) = match error {
            StoreError::SchemaTooNew { .. } => ("database_too_new", false),
            StoreError::Corrupt { .. } => ("database_damaged", false),
            _ => ("database_unavailable", true),
        };
        log::write(
            Level::Error,
            "database_error",
            &[("code", Value::Code(code))],
        );
        let message = match error {
            StoreError::Corrupt { .. } | StoreError::Io { .. } => error.to_string(),
            _ => format!("{error}: {}", path.display()),
        };
        Self {
            code: code.into(),
            message,
            retryable,
        }
    }
}

/// Counts the start and checks the audit log.
async fn check(store: &Store) -> Result<(u32, bool), StoreError> {
    let starts = store.write(count_start).await?;
    let intact = match store.read(audit::verify).await? {
        Integrity::Intact { entries } => {
            let fields = [("entries", Value::Number(entries))];
            log::write(Level::Info, "audit_log_intact", &fields);
            true
        }
        Integrity::Broken { seq } => {
            log::write(
                Level::Error,
                "audit_log_broken",
                &[("seq", Value::Number(seq))],
            );
            false
        }
    };
    Ok((starts, intact))
}

fn count_start(connection: &Connection) -> Result<u32, StoreError> {
    let sql = "INSERT INTO app_info VALUES ('starts', '1')
               ON CONFLICT (key) DO UPDATE SET value = value + 1
               RETURNING CAST(value AS INTEGER)";
    Ok(connection.query_row(sql, [], |row| row.get(0))?)
}

#[tauri::command]
pub(crate) fn app_status(database: tauri::State<Database>) -> Result<AppStatus, AppError> {
    database.status()
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use tempfile::tempdir;

    use super::*;

    #[tokio::test]
    async fn starts_counts_each_launch() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("app.db");
        for expected in [1, 2] {
            let database = Database::open(&path).await;
            let status = database.status().unwrap();
            assert_eq!(status.starts, expected);
            assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
            assert_eq!(status.sqlite_version, store::sqlite_version());
            database.close().await;
        }
    }

    #[tokio::test]
    async fn a_changed_audit_log_is_reported() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("app.db");
        let database = Database::open(&path).await;
        assert!(database.status().unwrap().audit_intact);
        database.close().await;

        Connection::open(&path)
            .unwrap()
            .execute(
                "INSERT INTO audit_log
                 VALUES (1, 0, 'user', 'x', NULL, NULL, zeroblob(32), zeroblob(32))",
                [],
            )
            .unwrap();
        let database = Database::open(&path).await;
        assert!(!database.status().unwrap().audit_intact);
        database.close().await;
    }

    #[test]
    fn store_errors_have_stable_codes() {
        let path = Path::new("folder/app.db");
        let error = |error: StoreError| AppError::new(&error, path);
        let too_new = error(StoreError::SchemaTooNew {
            found: 2,
            supported: 1,
        });
        let damaged = error(StoreError::Corrupt { path: path.into() });
        let unavailable = error(StoreError::Io {
            path: path.into(),
            source: io::Error::other("reason"),
        });

        assert_eq!(too_new.code, "database_too_new");
        assert_eq!(damaged.code, "database_damaged");
        assert_eq!(unavailable.code, "database_unavailable");
        assert_eq!(error(StoreError::Closed).code, "database_unavailable");
        assert!(!too_new.retryable && !damaged.retryable && unavailable.retryable);
        for error in [too_new, damaged, unavailable] {
            let shown = path.display().to_string();
            assert_eq!(error.message.matches(&shown).count(), 1, "{error:?}");
        }
    }

    #[tokio::test]
    async fn damaged_database_is_reported_and_kept() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("app.db");
        fs::write(&path, "not a database, but someone's data").unwrap();
        let database = Database::open(&path).await;
        assert_eq!(database.status().unwrap_err().code, "database_damaged");
        database.close().await;
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "not a database, but someone's data"
        );
    }
}
