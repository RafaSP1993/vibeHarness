use std::time::{Duration, Instant};

use domain::{Id, Labels, Part, PartBody};
use rusqlite::Connection;
use store::{CallEnd, Found, Instance, NewMessage, Setup, Started, Status, Store};
use tempfile::{TempDir, tempdir};

const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";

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

/// A question and its reply, with this reasoning.
async fn talk(store: &Store, chat: &Instance, question: &str, bodies: Vec<PartBody>) {
    let message = NewMessage::new(Id::new(), chat.id, question.into());
    let Ok(Started::New { turn_id }) = store.send(message).await else {
        panic!("not sent");
    };
    let setup = Setup {
        model_id: chat.model_id,
        prompt_version: 1,
        instruction_version: None,
    };
    let call = store.start_call(turn_id, domain::Micros::ZERO, setup, None, store::now());
    let call = call.await.unwrap();
    let parts = bodies.into_iter();
    let end = CallEnd {
        parts: parts
            .map(|body| Part::from_model(body, Labels::default()))
            .collect(),
        usage: None,
        status: Status::Completed,
        stop_reason: None,
        original_reason: None,
        error: None,
        charged: domain::Charged::No,
        replay: None,
        first_token_at: None,
        finished_at: store::now(),
    };
    store.finish_call(&call, &end).await.unwrap();
    store.finish_turn(turn_id, Status::Completed).await.unwrap();
}

async fn said(store: &Store, question: &str) -> Instance {
    let chat = chat(store, personal()).await;
    talk(store, &chat, question, Vec::new()).await;
    // So that the title does not have the words.
    store.rename_instance(chat.id, 1, "Charla").await.unwrap()
}

async fn search(store: &Store, words: &str) -> Vec<Found> {
    store.search(personal(), words).await.unwrap()
}

/// The excerpts, with the marked pieces between brackets.
async fn excerpts(store: &Store, words: &str) -> Vec<String> {
    let show = |found: Found| {
        let pieces = found.excerpt.unwrap_or_default().into_iter();
        let pieces = pieces.map(|piece| match piece.marked {
            true => format!("[{}]", piece.text),
            false => piece.text,
        });
        pieces.collect::<String>()
    };
    search(store, words).await.into_iter().map(show).collect()
}

#[tokio::test]
async fn finds_without_accents_or_capitals() {
    let (_dir, store) = new_store();
    said(&store, "La CANCIÓN del verano").await;
    for words in ["cancion", "CANCIÓN", "canción verano", "verano cancion"] {
        assert_eq!(search(&store, words).await.len(), 1, "{words}");
    }
    assert_eq!(
        excerpts(&store, "cancion").await,
        ["La [CANCIÓN] del verano"]
    );
    assert!(search(&store, "cancion invierno").await.is_empty());
}

#[tokio::test]
async fn finds_what_the_user_is_still_typing() {
    let (_dir, store) = new_store();
    said(&store, "Un presupuesto grande").await;
    assert_eq!(
        excerpts(&store, "un presu").await,
        ["[Un] [presupuesto] grande"]
    );
    // Only the last word can be a beginning.
    assert!(search(&store, "presu grande").await.is_empty());
}

#[tokio::test]
async fn strange_characters_are_only_text() {
    let (_dir, store) = new_store();
    said(&store, "body: uno-dos NEAR tres").await;
    for words in [
        "",
        " ",
        "-",
        "*",
        "\"",
        "\" OR *",
        "()",
        "\0",
        "^",
        "🙂",
        "a\0b",
        "zzz OR uno",
        "uno NOT zzz",
        "NEAR(uno tres)",
        "title:uno",
        "body : zzz",
        "{body}: zzz",
    ] {
        assert!(search(&store, words).await.is_empty(), "{words:?}");
    }
    for words in [
        "body:",
        "uno-dos",
        "NEAR",
        "\"uno\"",
        "dos*",
        "uno \" tres",
        "-uno",
    ] {
        assert_eq!(search(&store, words).await.len(), 1, "{words:?}");
    }
    let long = "x".repeat(100_000);
    assert!(search(&store, &long).await.is_empty());
    assert!(search(&store, &"uno ".repeat(10_000)).await.len() == 1);
}

#[tokio::test]
async fn never_finds_another_project() {
    let (_dir, store) = new_store();
    let other = store.create_project(Id::new(), "Otro").await.unwrap().id;
    let theirs = chat(&store, other).await;
    talk(&store, &theirs, "secreto", Vec::new()).await;
    assert!(search(&store, "secreto").await.is_empty());
    let found = store.search(other, "secreto").await.unwrap();
    assert_eq!(found[0].instance.id, theirs.id);
}

#[tokio::test]
async fn finds_replies_without_their_reasoning() {
    let (_dir, store) = new_store();
    let chat = chat(&store, personal()).await;
    let reply = vec![
        PartBody::Reasoning("pensamiento".into()),
        PartBody::Text("una res".into()),
        PartBody::Text("puesta".into()),
    ];
    talk(&store, &chat, "Hola", reply).await;
    assert!(search(&store, "pensamiento").await.is_empty());
    assert_eq!(excerpts(&store, "respuesta").await, ["una [respuesta]"]);
}

#[tokio::test]
async fn each_conversation_is_found_once() {
    let (_dir, store) = new_store();
    let first = said(&store, "perro viejo").await;
    talk(&store, &first, "perro nuevo", Vec::new()).await;
    let second = said(&store, "gato").await;
    store
        .rename_instance(second.id, 2, "Perro y gato")
        .await
        .unwrap();
    let found = search(&store, "perro").await;
    let ids: Vec<_> = found.iter().map(|found| found.instance.id).collect();
    // The last one used goes first. The title already shows why it was found.
    assert_eq!(ids, [second.id, first.id]);
    assert_eq!(excerpts(&store, "perro").await, ["", "[perro] nuevo"]);
    // The old title is forgotten.
    let renamed = store.rename_instance(second.id, 3, "Otra").await.unwrap();
    assert_eq!(renamed.version, 4);
    assert_eq!(search(&store, "perro").await.len(), 1);
    for _ in 0..55 {
        said(&store, "pez").await;
    }
    assert_eq!(search(&store, "pez").await.len(), 50);
}

fn has(dir: &TempDir, text: &str) -> bool {
    let files = std::fs::read_dir(dir.path()).unwrap();
    let mut files = files.map(|file| std::fs::read(file.unwrap().path()).unwrap());
    files.any(|bytes| {
        let mut parts = bytes.windows(text.len());
        parts.any(|part| part.eq_ignore_ascii_case(text.as_bytes()))
    })
}

#[tokio::test]
async fn a_deleted_conversation_leaves_no_word() {
    let (dir, store) = new_store();
    said(&store, "queda").await;
    let chat = said(&store, "una palabraunica").await;
    store
        .rename_instance(chat.id, 2, "titulounico")
        .await
        .unwrap();
    store.mark_instance(chat.id).await.unwrap();
    assert!(search(&store, "titulounico").await.is_empty());
    while store.delete_next_marked().await.unwrap() {}
    assert!(store.empty_log().await.unwrap());
    for word in ["palabraunica", "titulounico"] {
        assert!(!has(&dir, word), "{word}");
    }
    assert!(has(&dir, "queda"));
    assert_eq!(search(&store, "queda").await.len(), 1);
}

#[tokio::test]
async fn finds_what_was_there_before() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let old = Connection::open(&path).unwrap();
    for migration in [
        include_str!("../src/migrations/001_init.sql"),
        include_str!("../src/migrations/002_security.sql"),
        include_str!("../src/migrations/003_optional_limits.sql"),
        include_str!("../src/migrations/004_conversations.sql"),
        include_str!("files/version-4.sql"),
    ] {
        old.execute_batch(migration).unwrap();
    }
    old.pragma_update(None, "user_version", 4).unwrap();
    old.close().unwrap();
    let store = Store::open(&path).unwrap();
    // The title and the reply, but not the reasoning.
    for (words, found) in [("hola", 1), ("buenas", 1), ("hm", 0)] {
        assert_eq!(search(&store, words).await.len(), found, "{words}");
    }
}

/// `cargo test --release -p store --test search -- --ignored --nocapture`
#[tokio::test]
#[ignore = "slow"]
async fn is_quick_with_100_000_messages() {
    let (dir, store) = new_store();
    let start = Instant::now();
    let filled = store.write(|connection| {
        connection.execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO instances (id, project_id, kind, title, model_id, created_at, updated_at)
             SELECT printf('01990000-0000-7000-8000-%012d', i), projects.id, 'chat', 'Charla ' || i,
                    models.id, 0, i
             FROM n, projects, (SELECT id FROM models LIMIT 1) AS models;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
             INSERT INTO turns SELECT printf('01990000-0000-7000-9000-%012d', instances.rowid * 1000 + i),
                 id, i, 'completed', 0, 0 FROM instances, n;
             INSERT INTO messages SELECT id, instance_id, id, NULL, seq, 'user', 0, 1, 0 FROM turns;
             CREATE TEMP TABLE words AS
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
             SELECT i, substr('bcdfglmnprst', 1 + i % 12, 1) || substr('aeiou', 1 + i / 12 % 5, 1)
                 || substr('bcdfglmnprst', 1 + i / 60 % 12, 1)
                 || substr('aeiou', 1 + i / 720 % 5, 1) || (i % 7) AS word FROM n;
             CREATE UNIQUE INDEX temp.word ON words (i);
             UPDATE messages SET complete = 0",
        )?;
        let texts = "INSERT INTO parts (message_id, position, type, origin, authority, untrusted,
                                        private, body)
                     SELECT id, 0, 'text', 'user', 'instruction', 0, 0,
                         (WITH RECURSIVE n(i, r) AS (SELECT 1, abs(random() % 5000) + messages.seq * 0
                              UNION ALL SELECT i + 1, abs(random() % 5000) FROM n WHERE i < 60)
                          SELECT group_concat(word, ' ') || ' comun' FROM n JOIN words ON words.i = r + 1)
                     FROM messages";
        connection.execute(texts, [])?;
        Ok(connection.execute("UPDATE messages SET complete = 1", [])?)
    });
    assert_eq!(filled.await.unwrap(), 100_000);
    let size = std::fs::metadata(dir.path().join("app.db")).unwrap().len() / 1_000_000;
    println!("filled in {:?}, {size} MB", start.elapsed());
    for words in [
        "babe1",
        "ba",
        "bab",
        "babe",
        "comun",
        "ba co",
        "babe1 comu",
        "charla 7",
        "nada",
    ] {
        let start = Instant::now();
        let found = search(&store, words).await.len();
        let time = start.elapsed();
        println!("{words}: {found} in {time:?}");
        assert!(time < Duration::from_secs(1));
    }
}
