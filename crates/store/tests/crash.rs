use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use rusqlite::Connection;
use store::Store;

const PATH: &str = "STORE_CRASH_TEST_PATH";

/// Not a test: the process that `confirmed_writes_survive_a_kill` starts and kills.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "helper process"]
async fn crash_writer() {
    let Some(path) = std::env::var_os(PATH) else {
        return;
    };
    let store = Store::open(path.as_ref()).unwrap();
    let next = Arc::new(AtomicU32::new(0));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..4 {
        let (store, next) = (store.clone(), next.clone());
        tasks.spawn(async move {
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let sql = "INSERT INTO app_info VALUES (?1, 'v')";
                let job = move |c: &Connection| Ok(c.execute(sql, [n.to_string()])?);
                store.write(job).await.unwrap();
                println!("\nsaved {n}");
            }
        });
    }
    tasks.join_all().await;
}

#[test]
fn confirmed_writes_survive_a_kill() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    #[expect(clippy::disallowed_types, reason = "the test kills a copy of itself")]
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["crash_writer", "--exact", "--ignored", "--nocapture"])
        .env(PATH, &path)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();

    let mut saved = Vec::new();
    for line in lines.map_while(Result::ok) {
        if let Some(n) = line.strip_prefix("saved ") {
            saved.push(n.to_owned());
        }
        if saved.len() == 200 {
            child.kill().unwrap();
        }
    }
    child.wait().unwrap();

    assert!(saved.len() >= 200);
    drop(Store::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    for n in saved {
        connection
            .query_row("SELECT 1 FROM app_info WHERE key = ?1", [&n], |_| Ok(()))
            .unwrap_or_else(|_| panic!("{n} was confirmed and is missing"));
    }
    let check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}
