//! Local storage: SQLite with one writer and many readers.

mod error;
mod open;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

pub use error::StoreError;

/// The application database. Clones share the same connection.
#[derive(Clone, Debug)]
pub struct Store {
    _writer: Arc<Mutex<Connection>>,
}

impl Store {
    /// Opens the database, creating or migrating it if needed.
    /// A damaged or newer file is reported and never changed.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let writer = open::open_writer(path)?;
        Ok(Self {
            _writer: Arc::new(Mutex::new(writer)),
        })
    }
}

/// Version of the bundled SQLite library.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}
