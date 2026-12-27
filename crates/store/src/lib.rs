//! Local storage: SQLite with one writer and many readers.

/// Version of the bundled SQLite library.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}
