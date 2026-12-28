use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rusqlite::Connection;
use store::{Store, StoreError};
use tempfile::{TempDir, tempdir};
use tokio::task::{JoinSet, yield_now};

fn new_store() -> (TempDir, PathBuf, Store) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let store = Store::open(&path).unwrap();
    (dir, path, store)
}

fn insert(connection: &Connection, key: &str) -> Result<(), StoreError> {
    connection.execute("INSERT INTO app_info VALUES (?1, 'v')", [key])?;
    Ok(())
}

fn list(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement = connection.prepare("SELECT key FROM app_info ORDER BY key")?;
    let keys = statement.query_map([], |row| row.get(0))?;
    Ok(keys.collect::<Result<_, _>>()?)
}

/// Occupies the writer until the returned sender is used, so that later writes share a commit.
async fn hold_writer(store: &Store) -> mpsc::Sender<()> {
    let (release, released) = mpsc::channel();
    let (started, wait) = tokio::sync::oneshot::channel();
    let store = store.clone();
    tokio::spawn(async move {
        store
            .write(move |_| {
                started.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
            .await
    });
    wait.await.unwrap();
    release
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_writes_all_arrive() {
    let (_dir, _, store) = new_store();
    let mut tasks = JoinSet::new();
    for task in 0..100 {
        let store = store.clone();
        tasks.spawn(async move {
            for n in 0..50 {
                store
                    .write(move |c| insert(c, &format!("{task}-{n}")))
                    .await
                    .unwrap();
            }
        });
    }
    tasks.join_all().await;
    assert_eq!(store.read(list).await.unwrap().len(), 5000);
}

#[tokio::test]
async fn failed_job_does_not_affect_others() {
    let (_dir, _, store) = new_store();
    let release = hold_writer(&store).await;
    let (first, failed, last, ()) = tokio::join!(
        store.write(|c| insert(c, "first")),
        store.write(|c| {
            insert(c, "failed")?;
            insert(c, "failed")
        }),
        store.write(|c| insert(c, "last")),
        async { release.send(()).unwrap() },
    );
    first.unwrap();
    assert!(matches!(failed, Err(StoreError::Sqlite(_))));
    last.unwrap();
    assert_eq!(store.read(list).await.unwrap(), ["first", "last"]);
}

#[tokio::test]
async fn lost_transaction_is_reported_to_every_job_in_it() {
    let (_dir, _, store) = new_store();
    let release = hold_writer(&store).await;
    let (lost, cause, last, ()) = tokio::join!(
        store.write(|c| insert(c, "lost")),
        // SQLite rolls back by itself on some errors, such as a full disk.
        store.write(|c| Ok(c.execute_batch("ROLLBACK")?)),
        store.write(|c| insert(c, "last")),
        async { release.send(()).unwrap() },
    );
    assert!(lost.is_err());
    assert!(cause.is_err());
    last.unwrap();
    assert_eq!(store.read(list).await.unwrap(), ["last"]);
}

#[tokio::test]
async fn job_that_ignores_a_lost_transaction_saves_nothing() {
    let (_dir, _, store) = new_store();
    let write = store
        .write(|c| {
            insert(c, "before")?;
            // Undoes the whole transaction, as SQLite does on some disk errors.
            let sql = "INSERT OR ROLLBACK INTO app_info VALUES ('before', 'v')";
            assert!(c.execute(sql, []).is_err());
            let _ = insert(c, "after");
            Ok(())
        })
        .await;
    assert!(write.is_err());
    assert!(store.read(list).await.unwrap().is_empty());
    store.write(|c| insert(c, "next")).await.unwrap();
    assert_eq!(store.read(list).await.unwrap(), ["next"]);
}

#[tokio::test]
async fn panicking_job_does_not_stop_the_store() {
    let (_dir, _, store) = new_store();
    let write = store
        .write(|c| {
            insert(c, "k")?;
            panic!("expected in this test");
            #[allow(unreachable_code)]
            Ok(())
        })
        .await;
    assert!(matches!(write, Err(StoreError::Panicked)));
    for _ in 0..8 {
        let read = store
            .read(|_| -> Result<(), StoreError> { panic!("expected in this test") })
            .await;
        assert!(matches!(read, Err(StoreError::Panicked)));
    }
    store.write(|c| insert(c, "next")).await.unwrap();
    assert_eq!(store.read(list).await.unwrap(), ["next"]);
}

#[tokio::test]
async fn readers_do_not_wait_for_a_slow_writer() {
    let (_dir, _, store) = new_store();
    let release = hold_writer(&store).await;
    let read = tokio::time::timeout(Duration::from_secs(5), store.read(list));
    read.await.expect("the read waited for the writer").unwrap();
    release.send(()).unwrap();
}

#[tokio::test]
async fn readers_cannot_write() {
    let (_dir, _, store) = new_store();
    assert!(store.read(|c| insert(c, "k")).await.is_err());
    assert!(store.read(list).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_sees_a_single_moment() {
    let (_dir, _, store) = new_store();
    let (written, wait) = mpsc::channel();
    let (reading, started) = tokio::sync::oneshot::channel();
    let reader = store.clone();
    let read = tokio::spawn(async move {
        reader
            .read(move |c| {
                let before = list(c)?;
                reading.send(()).unwrap();
                wait.recv().unwrap();
                Ok((before, list(c)?))
            })
            .await
    });
    started.await.unwrap();
    store.write(|c| insert(c, "k")).await.unwrap();
    written.send(()).unwrap();
    let (before, after) = read.await.unwrap().unwrap();
    assert_eq!(before, after);
}

#[tokio::test]
async fn close_leaves_everything_in_the_main_file() {
    let (_dir, path, store) = new_store();
    store.write(|c| insert(c, "saved")).await.unwrap();
    let (started, reading) = tokio::sync::oneshot::channel();
    let slow = store.clone();
    let slow = tokio::spawn(async move {
        slow.read(move |c| {
            let result = list(c);
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            result
        })
        .await
    });
    reading.await.unwrap();
    store.close().await;

    assert_eq!(slow.await.unwrap().unwrap(), ["saved"]);
    assert!(!path.with_extension("db-wal").exists());
}

#[tokio::test]
async fn close_finishes_pending_writes() {
    let (_dir, path, store) = new_store();
    let release = hold_writer(&store).await;
    let mut writes = JoinSet::new();
    let started = Arc::new(AtomicUsize::new(0));
    for n in 0..100 {
        let (store, started) = (store.clone(), started.clone());
        writes.spawn(async move {
            started.fetch_add(1, Ordering::Relaxed);
            store.write(move |c| insert(c, &n.to_string())).await
        });
    }
    while started.load(Ordering::Relaxed) < 100 {
        yield_now().await;
    }
    release.send(()).unwrap();
    store.close().await;

    for result in writes.join_all().await {
        result.unwrap();
    }
    assert_eq!(list(&Connection::open(&path).unwrap()).unwrap().len(), 100);
    assert!(matches!(store.read(list).await, Err(StoreError::Closed)));
    let write = store.write(|c| insert(c, "late")).await;
    assert!(matches!(write, Err(StoreError::Closed)));
    store.close().await;
}
