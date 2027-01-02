use std::fs;
use std::path::Path;

use rusqlite::Connection;
use store::{Store, StoreError};
use tempfile::tempdir;

/// Opens and closes the database, waiting until its files are free.
fn open_and_close(path: &Path) -> Result<(), StoreError> {
    let store = Store::open(path)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(store.close());
    Ok(())
}

fn save(path: &Path, value: &str) {
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO app_info (key, value) VALUES ('k', ?1)",
            [value],
        )
        .unwrap();
}

fn saved(path: &Path) -> String {
    Connection::open(path)
        .unwrap()
        .query_row("SELECT value FROM app_info WHERE key = 'k'", [], |r| {
            r.get(0)
        })
        .unwrap()
}

#[test]
fn reopening_keeps_data() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    open_and_close(&path).unwrap();
    save(&path, "v");
    open_and_close(&path).unwrap();
    assert_eq!(saved(&path), "v");
}

#[test]
fn rejects_newer_schema() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 999)
        .unwrap();
    let before = fs::read(&path).unwrap();

    let error = Store::open(&path).unwrap_err();

    assert!(matches!(
        error,
        StoreError::SchemaTooNew {
            found: 999,
            supported: 11
        }
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn reports_newer_schema_it_cannot_read() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE t (x); PRAGMA user_version = 999; PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = 'CREATE TABLE t (x) FUTURE_OPTION';",
        )
        .unwrap();
    let error = Store::open(&path).unwrap_err();
    assert!(matches!(error, StoreError::SchemaTooNew { found: 999, .. }));
}

#[test]
fn reports_damaged_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut content = b"not a database".to_vec();
    content.resize(8192, 0);
    fs::write(&path, &content).unwrap();

    let error = Store::open(&path).unwrap_err();

    assert!(matches!(error, StoreError::Corrupt { path: p } if p == path));
    assert_eq!(fs::read(&path).unwrap(), content);
}

#[test]
fn reports_damaged_schema() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    open_and_close(&path).unwrap();
    let mut content = fs::read(&path).unwrap();
    content[100..].fill(0xFF); // Keeps the file header, breaks the first page.
    fs::write(&path, &content).unwrap();

    let error = Store::open(&path).unwrap_err();

    assert!(matches!(error, StoreError::Corrupt { path: p } if p == path));
    assert_eq!(fs::read(&path).unwrap(), content);
}

#[test]
fn opens_path_with_spaces_and_accents() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("José Pérez ñ").join("app.db");
    open_and_close(&path).unwrap();
    assert!(path.is_file());
}

#[test]
fn reports_unusable_folder() {
    let dir = tempdir().unwrap();
    let parent = dir.path().join("file");
    fs::write(&parent, "").unwrap();
    let path = parent.join("app.db");
    let error = Store::open(&path).unwrap_err();
    assert!(matches!(error, StoreError::Io { path: p, .. } if p == path));
}

#[test]
fn reports_a_folder_in_place_of_the_file() {
    let dir = tempdir().unwrap();
    let error = Store::open(dir.path()).unwrap_err();
    assert!(matches!(error, StoreError::Io { path: p, .. } if p == dir.path()));
}

/// Copies the database and its side files while they are in use, as a crash would leave them.
fn copy_as_after_crash(from: &Path, to: &Path) {
    for suffix in ["", "-wal", "-journal"] {
        let source = format!("{}{suffix}", from.display());
        if Path::new(&source).exists() {
            fs::copy(source, format!("{}{suffix}", to.display())).unwrap();
        }
    }
}

#[test]
fn recovers_confirmed_data_after_a_crash() {
    let dir = tempdir().unwrap();
    let (live, crashed) = (dir.path().join("live.db"), dir.path().join("crashed.db"));
    open_and_close(&live).unwrap();
    let connection = Connection::open(&live).unwrap();
    connection
        .execute("INSERT INTO app_info VALUES ('k', 'v')", [])
        .unwrap();
    copy_as_after_crash(&live, &crashed);
    assert!(dir.path().join("crashed.db-wal").exists());

    open_and_close(&crashed).unwrap();

    assert_eq!(saved(&crashed), "v");
}

#[test]
fn keeps_the_wal_when_the_main_file_is_lost() {
    for lost in ["empty", "missing"] {
        let dir = tempdir().unwrap();
        let (live, crashed) = (dir.path().join("live.db"), dir.path().join("crashed.db"));
        let wal = dir.path().join("crashed.db-wal");
        open_and_close(&live).unwrap();
        let connection = Connection::open(&live).unwrap();
        connection
            .execute("INSERT INTO app_info VALUES ('k', 'v')", [])
            .unwrap();
        copy_as_after_crash(&live, &crashed);
        match lost {
            "empty" => fs::write(&crashed, "").unwrap(),
            _ => fs::remove_file(&crashed).unwrap(),
        }
        let before = fs::read(&wal).unwrap();

        let error = Store::open(&crashed).unwrap_err();

        assert!(matches!(error, StoreError::Corrupt { path: p } if p == crashed));
        assert_eq!(fs::read(&wal).unwrap(), before, "{lost}");
    }
}

#[test]
fn recovers_from_an_interrupted_first_start() {
    // Before WAL is on, SQLite uses a rollback journal, which only a writer can recover.
    let dir = tempdir().unwrap();
    let (live, crashed) = (dir.path().join("live.db"), dir.path().join("crashed.db"));
    let connection = Connection::open(&live).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE t (x); INSERT INTO t VALUES (zeroblob(100000));
             PRAGMA cache_size = 1;
             BEGIN; UPDATE t SET x = randomblob(100000); INSERT INTO t VALUES (randomblob(100000));",
        )
        .unwrap();
    copy_as_after_crash(&live, &crashed);
    assert!(dir.path().join("crashed.db-journal").exists());

    open_and_close(&crashed).unwrap();
}

#[test]
fn a_milestone_0_database_is_migrated() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(include_str!("../src/migrations/001_init.sql"))
        .unwrap();
    old.pragma_update(None, "user_version", 1).unwrap();
    drop(old);
    save(&path, "v");

    open_and_close(&path).unwrap();

    assert_eq!(saved(&path), "v");
    let connection = Connection::open(&path).unwrap();
    let text = |sql: &str| -> String { connection.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(text("SELECT name FROM projects"), "Personal");
    assert!(
        text("SELECT id FROM projects")
            .parse::<domain::Id>()
            .is_ok()
    );
    let tables =
        "SELECT group_concat(name, ' ' ORDER BY name) FROM sqlite_schema WHERE type = 'table'";
    assert_eq!(
        text(tables),
        "allowed_domains app_info approvals audit_log budgets instances \
         instruction_versions messages model_calls model_prices models parts project_providers projects providers \
         queued_messages queued_quotes replay_records search search_config search_content \
         search_data search_docsize search_idx search_items spending tool_permissions turns \
         usage_history"
    );
}

#[test]
fn old_default_limits_disappear_and_chosen_ones_stay() {
    // The app saved every limit together, with an entry in the audit log.
    let saved = "UPDATE budgets SET max_cost = 250000, max_calls = 3 WHERE scope = 'turn';
                 INSERT INTO audit_log VALUES
                     (1, 0, 'user', 'limits_saved', NULL, NULL, zeroblob(32), zeroblob(32))";
    for (change, expected) in [("", "- 25 -"), (saved, "250000 3 5000000")] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("app.db");
        let old = Connection::open(&path).unwrap();
        for migration in [
            include_str!("../src/migrations/001_init.sql"),
            include_str!("../src/migrations/002_security.sql"),
            change,
        ] {
            old.execute_batch(migration).unwrap();
        }
        old.pragma_update(None, "user_version", 2).unwrap();
        drop(old);

        open_and_close(&path).unwrap();

        let connection = Connection::open(&path).unwrap();
        let sql = "SELECT concat_ws(' ', ifnull(turn.max_cost, '-'), turn.max_calls,
                                    ifnull(day.max_cost, '-'))
                   FROM budgets AS turn, budgets AS day
                   WHERE turn.scope = 'turn' AND day.scope = 'day'";
        let found: String = connection.query_row(sql, [], |row| row.get(0)).unwrap();
        assert_eq!(found, expected, "{change}");
    }
}
