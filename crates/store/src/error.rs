use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(
        "the database has version {found}, but this app supports up to {supported}; update the app"
    )]
    SchemaTooNew { found: usize, supported: usize },
    #[error("the database is damaged: {}", path.display())]
    Corrupt { path: PathBuf },
    #[error("cannot use {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("a database job failed unexpectedly")]
    Panicked,
    #[error("a saved value is not valid")]
    Invalid,
    #[error("the database is closed")]
    Closed,
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}
