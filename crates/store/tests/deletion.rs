use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use domain::{Action, Charged, Effect, Id, Labels, Micros, Part, PartBody, Usage};
use rusqlite::Connection;
use store::{
    CallEnd, ConversationError, Instance, NewMessage, ProjectError, Retention, Setup, Started,
    Status, Store,
};
use tempfile::{TempDir, tempdir};

const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";
const DAY: i64 = 24 * 60 * 60 * 1000;

fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    (dir, store)
}

fn personal() -> Id {
    PERSONAL.parse().unwrap()
}

async fn chat(store: &Store, project: Id) -> Instance {
    let model = store.models().await.unwrap()[0].id;
    let made = store.create_instance(Id::new(), project, model).await;
    made.unwrap()
}

/// A message, its reply and what waits after it.
async fn talk(store: &Store, chat: &Instance, text: &str) -> Id {
    let message = |text: &str| NewMessage::new(Id::new(), chat.id, text.into());
    let Ok(Started::New { turn_id }) = store.send(message(text)).await else {
        panic!("not sent");
    };
    let setup = Setup {
        model_id: chat.model_id,
        prompt_version: 1,
        instruction_version: None,
    };
    let highest = Micros::new(9_000).unwrap();
    let call = store
        .start_call(turn_id, highest, setup, None, store::now())
        .await;
    let call = call.unwrap();
    let body = PartBody::Text(format!("{text} too"));
    let end = CallEnd {
        parts: vec![Part::from_model(body, Labels::default())],
        usage: Some(Usage {
            input_uncached: Some(100),
            output: Some(50),
            ..Usage::default()
        }),
        status: Status::Completed,
        stop_reason: None,
        original_reason: None,
        error: None,
        charged: Charged::Unknown,
        replay: Some(domain::Replay {
            format: "x".into(),
            body: text.into(),
        }),
        first_token_at: None,
        finished_at: store::now(),
    };
    store.finish_call(&call, &end).await.unwrap();
    turn_id
}

async fn delete_all(store: &Store) {
    while store.delete_next_marked().await.unwrap() {}
}

/// How many rows each table has, except the ones that stay.
async fn rows(store: &Store) -> Vec<(String, i64)> {
    let read = store.read(|connection| {
        let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT IN
                       ('audit_log', 'spending', 'usage_history',
                        'search_data', 'search_idx', 'search_docsize')
                   ORDER BY name";
        let mut statement = connection.prepare(sql)?;
        let names = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut rows = Vec::new();
        for name in names.collect::<Result<Vec<_>, _>>()? {
            let sql = format!("SELECT count(*) FROM {name}");
            rows.push((name, connection.query_row(&sql, [], |row| row.get(0))?));
        }
        Ok(rows)
    });
    read.await.unwrap()
}

fn has(dir: &TempDir, text: &str) -> bool {
    let files = std::fs::read_dir(dir.path()).unwrap();
    let mut files = files.map(|file| std::fs::read(file.unwrap().path()).unwrap());
    files.any(|bytes| {
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

async fn number(store: &Store, sql: &'static str) -> i64 {
    let read = store.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get(0))?));
    read.await.unwrap()
}

#[tokio::test]
async fn deleting_leaves_nothing_behind() {
    let (dir, store) = new_store();
    let project = store.create_project(Id::new(), "Otro").await.unwrap().id;
    let before = rows(&store).await;
    let word = "UNIQUEWORD";
    let chat = chat(&store, project).await;
    let turn = talk(&store, &chat, word).await;
    let waits = NewMessage::new(Id::new(), chat.id, word.into());
    assert_eq!(store.send(waits).await.unwrap(), Started::Waiting);
    let host = domain::Host::parse("example.com").unwrap();
    let action = Action {
        project_id: project,
        instance_id: chat.id,
        tool: "fetch".into(),
        arguments: word.into(),
        effect: Effect::SendOut { host },
    };
    store
        .request_approval(action, Labels::default(), store::now())
        .await
        .unwrap();
    assert!(has(&dir, word));

    store.mark_instance(chat.id).await.unwrap();
    let again = store.mark_instance(chat.id).await;
    assert!(matches!(again, Err(ConversationError::NotFound)));
    assert!(store.instance(chat.id).await.unwrap().is_none());
    assert!(
        store
            .instances(project, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    let late = NewMessage::new(Id::new(), chat.id, "x".into());
    assert!(matches!(
        store.send(late).await,
        Err(ConversationError::NotFound)
    ));
    // While the reply is being written, it has to wait. Nothing else starts.
    delete_all(&store).await;
    assert_ne!(rows(&store).await, before);
    let ended = store.finish_turn(turn, Status::Stopped).await.unwrap();
    assert!(ended.next.is_none());
    delete_all(&store).await;
    assert_eq!(rows(&store).await, before);

    assert!(store.empty_log().await.unwrap());
    assert!(!has(&dir, word));
    assert_eq!(
        number(&store, "SELECT sum(calls) FROM usage_history").await,
        1
    );
}

#[tokio::test]
async fn the_totals_and_the_spending_stay() {
    let (_dir, store) = new_store();
    let mut chats = Vec::new();
    for _ in 0..2 {
        let chat = chat(&store, personal()).await;
        let turn = talk(&store, &chat, "Hola").await;
        store.finish_turn(turn, Status::Completed).await.unwrap();
        chats.push(chat.id);
    }
    let spent = store.day_spending(store::now()).await.unwrap().used;
    for id in chats {
        store.mark_instance(id).await.unwrap();
    }
    delete_all(&store).await;
    let day = store.day_spending(store::now()).await.unwrap();
    assert_eq!(day.used, spent);
    let read = store.read(move |connection| {
        let sql = "SELECT day, calls, errors, input_uncached, cache_read, output, cost
                   FROM usage_history";
        let mut statement = connection.prepare(sql)?;
        let rows = statement.query_map([], |row| {
            let number = |index| row.get::<_, i64>(index);
            let numbers = [
                number(1)?,
                number(2)?,
                number(3)?,
                number(4)?,
                number(5)?,
                number(6)?,
            ];
            Ok((row.get::<_, String>(0)?, numbers))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    });
    let expected = [(day.date, [2, 0, 200, 0, 100, spent.get()])];
    assert_eq!(read.await.unwrap(), expected);
}

#[tokio::test]
async fn a_deleted_unknown_cost_is_still_marked() {
    let (_dir, store) = new_store();
    for unknown in [false, true, false] {
        let chat = chat(&store, personal()).await;
        let turn = talk(&store, &chat, "Hola").await;
        store.finish_turn(turn, Status::Completed).await.unwrap();
        if unknown {
            let sql = "UPDATE model_calls SET cost_is_maximum = 1";
            let write = store.write(|connection| Ok(connection.execute(sql, [])?));
            assert_eq!(write.await.unwrap(), 1);
        }
        store.mark_instance(chat.id).await.unwrap();
        delete_all(&store).await;
        let marked = number(&store, "SELECT has_maximum FROM usage_history").await;
        let calls = number(&store, "SELECT calls FROM usage_history").await;
        // Once marked, it stays.
        assert_eq!(marked == 1, calls > 1);
    }
}

#[tokio::test]
async fn a_restart_goes_on_deleting() {
    let (dir, store) = new_store();
    let project = store.create_project(Id::new(), "Otro").await.unwrap().id;
    for _ in 0..3 {
        chat(&store, project).await;
    }
    assert!(store.mark_project(project).await.unwrap().is_empty());
    assert!(store.delete_next_marked().await.unwrap());
    store.close().await;
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    assert_eq!(store.projects().await.unwrap().len(), 1);
    delete_all(&store).await;
    assert_eq!(number(&store, "SELECT count(*) FROM instances").await, 0);
    assert_eq!(number(&store, "SELECT count(*) FROM projects").await, 1);
}

#[tokio::test]
async fn the_last_project_cannot_be_deleted() {
    let (_dir, store) = new_store();
    let last = store.mark_project(personal()).await;
    assert!(matches!(last, Err(ProjectError::LastProject)));
    let other = store.create_project(Id::new(), "Otro").await.unwrap().id;
    let running = chat(&store, personal()).await;
    talk(&store, &running, "Hola").await;
    chat(&store, personal()).await;
    let marked = store.mark_project(personal()).await.unwrap();
    assert_eq!(marked, [running.id]);
    for id in [other, personal(), Id::new()] {
        let refused = store.mark_project(id).await.unwrap_err();
        let last = matches!(refused, ProjectError::LastProject);
        assert_eq!(last, id == other, "{refused}");
    }
    let names = store.projects().await.unwrap();
    assert_eq!(names.len(), 1);
}

#[tokio::test]
async fn a_big_project_does_not_stop_the_others() {
    let (_dir, store) = new_store();
    let project = store.create_project(Id::new(), "Otro").await.unwrap().id;
    let filled = store.write(move |connection| {
        let id = project.to_string();
        connection.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
             INSERT INTO instances (id, project_id, kind, title, model_id, created_at, updated_at)
             SELECT printf('01990000-0000-7000-8000-%012d', i), ?1, 'chat', '', models.id, 0, 0
             FROM n, (SELECT id FROM models LIMIT 1) AS models",
            [&id],
        )?;
        connection.execute_batch(
            "INSERT INTO turns SELECT printf('01990000-0000-7000-9000-%012d', rowid + i * 1000),
                 id, i, 'completed', 0, 0 FROM instances, (SELECT 1 AS i UNION SELECT 2);
             INSERT INTO messages SELECT turns.id, instance_id, turns.id, NULL, seq, 'user', 0, 1, 0
             FROM turns;
             INSERT INTO parts (message_id, position, type, origin, authority, untrusted, private,
                                body)
             SELECT id, 0, 'text', 'user', 'instruction', 0, 0, hex(randomblob(5000))
             FROM messages;
             UPDATE messages SET complete = 1",
        )?;
        Ok(())
    });
    filled.await.unwrap();
    store.mark_project(project).await.unwrap();
    let deleted = Arc::new(AtomicUsize::new(0));
    let deleting = {
        let (store, deleted) = (store.clone(), deleted.clone());
        tokio::spawn(async move {
            while store.delete_next_marked().await.unwrap() {
                deleted.fetch_add(1, Ordering::Relaxed);
            }
        })
    };
    // Not in seconds: a slow disk also stops for seconds the writes that wait for nothing.
    let mut most = 0;
    while !deleting.is_finished() {
        let before = deleted.load(Ordering::Relaxed);
        chat(&store, personal()).await;
        most = most.max(deleted.load(Ordering::Relaxed) - before);
    }
    deleting.await.unwrap();
    assert_eq!(deleted.load(Ordering::Relaxed), 501);
    assert!(most <= 3, "a write waited for {most} conversations");
    assert_eq!(number(&store, "SELECT count(*) FROM projects").await, 1);
}

/// Changes when a conversation was used for the last time.
async fn used_at(store: &Store, chat: &Instance, time: i64) {
    let id = chat.id.to_string();
    let work = store.write(move |connection: &Connection| {
        let sql = "UPDATE instances SET updated_at = ?2 WHERE id = ?1";
        Ok(connection.execute(sql, rusqlite::params![id, time])?)
    });
    work.await.unwrap();
}

#[tokio::test]
async fn only_what_is_older_expires() {
    let (_dir, store) = new_store();
    let now = 1_800_000_000_000;
    let mut chats = Vec::new();
    for time in [now, now - 30 * DAY, now - 30 * DAY - 1, 0, 0] {
        let chat = chat(&store, personal()).await;
        used_at(&store, &chat, time).await;
        chats.push(chat);
    }
    // A reply is being written, and one waits after a failure.
    talk(&store, &chats[3], "Hola").await;
    let turn = talk(&store, &chats[4], "Hola").await;
    let waits = NewMessage::new(Id::new(), chats[4].id, "x".into());
    store.send(waits).await.unwrap();
    store.finish_turn(turn, Status::Failed).await.unwrap();
    for chat in &chats[3..] {
        used_at(&store, chat, 0).await;
    }

    assert_eq!(store.count_expired(30, now).await.unwrap(), 1);
    assert_eq!(store.count_expired(90, now).await.unwrap(), 0);
    assert_eq!(store.retention().await.unwrap(), Retention::Forever);
    assert_eq!(store.mark_expired(now).await.unwrap(), 0);
    for (retention, expired) in [
        (Retention::Days(90), 0),
        (Retention::Days(7), 0),
        (Retention::Days(0), 0),
        (Retention::Forever, 0),
        (Retention::Days(30), 1),
    ] {
        store.save_retention(retention).await.unwrap();
        assert_eq!(
            store.mark_expired(now).await.unwrap(),
            expired,
            "{retention:?}"
        );
    }
    assert!(store.instance(chats[2].id).await.unwrap().is_none());
    assert_eq!(store.retention().await.unwrap(), Retention::Days(30));
}
