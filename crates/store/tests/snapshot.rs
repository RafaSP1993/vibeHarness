//! Copies of the database while it is used.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use store::{Store, StoreError, check_copy, needs_migration, snapshot_of};
use tempfile::tempdir;

/// A database of the first milestone.
fn old_database(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(include_str!("../src/migrations/001_init.sql"))
        .unwrap();
    connection
        .execute("INSERT INTO app_info VALUES ('k', 'old')", [])
        .unwrap();
    connection.pragma_update(None, "user_version", 1).unwrap();
}

fn count(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row("SELECT count(*) FROM app_info", [], |row| row.get(0))
}

async fn add(store: &Store, key: String) {
    let add = move |connection: &Connection| {
        connection.execute("INSERT INTO app_info VALUES (?1, 'v')", [key])?;
        Ok(())
    };
    store.write(add).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_has_everything_that_was_saved() {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    for i in 0..50 {
        add(&store, format!("before-{i}")).await;
    }
    let writers: Vec<_> = (0..4)
        .map(|writer| {
            let store = store.clone();
            tokio::spawn(async move {
                for i in 0..50 {
                    add(&store, format!("{writer}-{i}")).await;
                }
            })
        })
        .collect();
    for i in 0..5 {
        let copy = dir.path().join(format!("copy-{i}.db"));
        store.snapshot(&copy).await.unwrap();
        check_copy(&copy).unwrap();
        let saved = count(&Connection::open(&copy).unwrap()).unwrap();
        assert!((50..=250).contains(&saved), "{saved}");
    }
    for writer in writers {
        writer.await.unwrap();
    }
    let copy = dir.path().join("last.db");
    store.snapshot(&copy).await.unwrap();
    assert_eq!(count(&Connection::open(&copy).unwrap()).unwrap(), 250);
    store.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_does_not_stop_the_writer() {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    let fill = |connection: &Connection| {
        connection.execute_batch(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60)
             INSERT INTO app_info SELECT 'big-' || i, hex(randomblob(500000)) FROM n",
        )?;
        Ok(())
    };
    store.write(fill).await.unwrap();
    let copy = dir.path().join("copy.db");
    let copying = tokio::spawn({
        let store = store.clone();
        async move { store.snapshot(&copy).await }
    });
    let mut slowest = Duration::ZERO;
    for i in 0..20 {
        let start = Instant::now();
        add(&store, format!("small-{i}")).await;
        slowest = slowest.max(start.elapsed());
    }
    copying.await.unwrap().unwrap();
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    store.close().await;
}

#[tokio::test]
async fn a_snapshot_is_one_file_and_replaces_another() {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    let folder = dir.path().join("copies");
    fs::create_dir(&folder).unwrap();
    let copy = folder.join("copy.db");
    fs::write(&copy, "what a cut copy left behind").unwrap();
    store.snapshot(&copy).await.unwrap();
    check_copy(&copy).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    store.close().await;
}

#[tokio::test]
async fn an_old_database_can_be_copied_before_it_changes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    assert!(!needs_migration(&path).unwrap(), "there is nothing yet");
    old_database(&path);
    assert!(needs_migration(&path).unwrap());

    let copy = dir.path().join("copy.db");
    snapshot_of(&path, &copy).unwrap();
    check_copy(&copy).unwrap();
    for file in [&path, &copy] {
        let connection = Connection::open(file).unwrap();
        let version = |row: &rusqlite::Row| row.get::<_, u32>(0);
        assert_eq!(
            connection.query_row("PRAGMA user_version", [], version),
            Ok(1)
        );
        assert_eq!(count(&connection), Ok(1));
    }
    Store::open(&path).unwrap().close().await;
    assert!(!needs_migration(&path).unwrap());
}

#[test]
fn check_copy_refuses_what_is_not_our_database() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("copy.db");
    let corrupt = |path: &Path| matches!(check_copy(path), Err(StoreError::Corrupt { .. }));
    assert!(matches!(check_copy(&path), Err(StoreError::Io { .. })));
    fs::write(&path, "").unwrap();
    assert!(corrupt(&path));
    fs::write(&path, "a text that is long enough to not be a database").unwrap();
    assert!(corrupt(&path));

    fs::remove_file(&path).unwrap();
    old_database(&path);
    check_copy(&path).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE a (id INTEGER PRIMARY KEY) STRICT;
             CREATE TABLE b (a INTEGER REFERENCES a (id)) STRICT;
             PRAGMA foreign_keys = OFF; INSERT INTO b VALUES (1)",
        )
        .unwrap();
    assert!(corrupt(&path), "a row points to nothing");
    connection.execute_batch("DELETE FROM b").unwrap();
    check_copy(&path).unwrap();
    connection.pragma_update(None, "user_version", 999).unwrap();
    let answer = check_copy(&path);
    assert!(matches!(answer, Err(StoreError::SchemaTooNew { .. })));
    connection.pragma_update(None, "user_version", 1).unwrap();
    drop(connection);

    // A page in the middle with other bytes.
    let mut bytes = fs::read(&path).unwrap();
    let middle = bytes.len() / 2 / 4096 * 4096;
    bytes[middle..middle + 4096].fill(7);
    fs::write(&path, bytes).unwrap();
    assert!(corrupt(&path));
}

/// Run by hand: `cargo test --release -p store --test snapshot -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "writes several GB"]
async fn measures_a_big_database() {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    for part in 0..14 {
        let fill = move |connection: &Connection| {
            connection.execute(
                "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
                 INSERT INTO app_info SELECT ?1 || '-' || i, hex(randomblob(5000)) FROM n",
                [part],
            )?;
            Ok(())
        };
        store.write(fill).await.unwrap();
    }
    let copy = dir.path().join("copy.db");
    let start = Instant::now();
    let copying = tokio::spawn({
        let (store, copy) = (store.clone(), copy.clone());
        async move { store.snapshot(&copy).await }
    });
    let mut slowest = Duration::ZERO;
    let mut number = 0;
    while !copying.is_finished() {
        let start = Instant::now();
        add(&store, format!("small-{number}")).await;
        slowest = slowest.max(start.elapsed());
        number += 1;
    }
    copying.await.unwrap().unwrap();
    let copied = start.elapsed();
    let start = Instant::now();
    check_copy(&copy).unwrap();
    println!(
        "{} MB: copied in {copied:?}, checked in {:?}, slowest of {number} writes {slowest:?}",
        fs::metadata(&copy).unwrap().len() / 1_000_000,
        start.elapsed(),
    );
    store.close().await;
}
