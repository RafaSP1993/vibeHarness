use std::path::{Path, PathBuf};

use domain::{Action, Effect, Id};
use rusqlite::Connection;
use store::audit::{self, Actor, Entry, Integrity};
use store::{Store, StoreError};
use tempfile::{TempDir, tempdir};

fn entry(action: &'static str) -> Entry {
    let hash = Action {
        project_id: Id::new(),
        instance_id: Id::new(),
        tool: "tool".into(),
        arguments: "{}".into(),
        effect: Effect::Inside,
    }
    .hash();
    Entry {
        actor: Actor::User,
        action,
        object_id: Some("object".into()),
        args_hash: Some(hash),
    }
}

/// A closed database with three entries; the second has no optional values.
async fn three_entries() -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let store = Store::open(&path).unwrap();
    let bare = Entry {
        actor: Actor::Harness,
        object_id: None,
        args_hash: None,
        ..entry("second")
    };
    for entry in [entry("first"), bare, entry("third")] {
        store
            .write(move |connection| audit::append(connection, &entry))
            .await
            .unwrap();
    }
    store.close().await;
    (dir, path)
}

async fn verify(path: &Path) -> Integrity {
    let store = Store::open(path).unwrap();
    let result = store.read(audit::verify).await.unwrap();
    store.close().await;
    result
}

/// Changes the file as someone outside the app would.
fn tamper(path: &Path, sql: &str) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(
            "DROP TRIGGER audit_log_no_update;
             DROP TRIGGER audit_log_no_delete;
             DROP TRIGGER audit_log_no_replace;",
        )
        .unwrap();
    assert!(connection.execute(sql, []).unwrap() > 0, "{sql}");
}

#[tokio::test]
async fn an_empty_log_is_intact() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    assert_eq!(verify(&path).await, Integrity::Intact { entries: 0 });
}

#[tokio::test]
async fn each_entry_seals_the_previous_one() {
    let (_dir, path) = three_entries().await;
    assert_eq!(verify(&path).await, Integrity::Intact { entries: 3 });
}

#[tokio::test]
async fn a_changed_entry_is_found() {
    let cases = [
        ("UPDATE audit_log SET action = 'x' WHERE seq = 2", 2),
        ("UPDATE audit_log SET time = time + 1 WHERE seq = 2", 2),
        ("UPDATE audit_log SET actor = 'user' WHERE seq = 2", 2),
        ("UPDATE audit_log SET object_id = '' WHERE seq = 2", 2),
        (
            "UPDATE audit_log SET args_hash = zeroblob(32) WHERE seq = 2",
            2,
        ),
        (
            "UPDATE audit_log SET prev_hash = zeroblob(32) WHERE seq = 2",
            2,
        ),
        ("UPDATE audit_log SET hash = zeroblob(32) WHERE seq = 2", 2),
        ("UPDATE audit_log SET seq = 4 WHERE seq = 3", 4),
        ("DELETE FROM audit_log WHERE seq = 1", 2),
        ("DELETE FROM audit_log WHERE seq = 2", 3),
    ];
    for (sql, seq) in cases {
        let (_dir, path) = three_entries().await;
        tamper(&path, sql);
        assert_eq!(verify(&path).await, Integrity::Broken { seq }, "{sql}");
    }
}

#[tokio::test]
async fn entries_cannot_be_changed_or_deleted() {
    let (_dir, path) = three_entries().await;
    let connection = Connection::open(&path).unwrap();
    for sql in [
        "UPDATE audit_log SET action = 'x' WHERE seq = 2",
        "DELETE FROM audit_log",
        "INSERT OR REPLACE INTO audit_log SELECT * FROM audit_log WHERE seq = 2",
    ] {
        let error = connection.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("cannot be changed"), "{sql}: {error}");
    }
    drop(connection);
    assert_eq!(verify(&path).await, Integrity::Intact { entries: 3 });
}

#[tokio::test]
async fn an_entry_is_saved_with_its_change_or_not_at_all() {
    let (_dir, path) = three_entries().await;
    let store = Store::open(&path).unwrap();
    let failed = store
        .write(|connection| {
            audit::append(connection, &entry("fourth"))?;
            Err::<(), _>(StoreError::Closed)
        })
        .await;
    assert!(failed.is_err());
    store.close().await;
    assert_eq!(verify(&path).await, Integrity::Intact { entries: 3 });
}
