use domain::{Host, Id};
use rusqlite::Connection;
use store::{ConversationError, Instance, NewMessage, Project, ProjectError, Started, Store};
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

async fn project(store: &Store, name: &str) -> Project {
    store.create_project(Id::new(), name).await.unwrap()
}

async fn chat(store: &Store, project_id: Id) -> Instance {
    let model = store.models().await.unwrap()[0].id;
    let made = store.create_instance(Id::new(), project_id, model).await;
    made.unwrap()
}

#[tokio::test]
async fn projects_are_created_once_and_renamed() {
    let (_dir, store) = new_store();
    let id = Id::new();
    let made = store.create_project(id, "  Mi \n proyecto ").await.unwrap();
    assert_eq!((made.name.as_str(), made.version), ("Mi proyecto", 1));
    let again = store.create_project(id, "Mi proyecto").await.unwrap();
    assert_eq!(again, made);
    let other = store.create_project(id, "Otro").await;
    assert!(matches!(other, Err(ProjectError::Changed)));

    let renamed = store.rename_project(id, 1, "Trabajo").await.unwrap();
    assert_eq!((renamed.name.as_str(), renamed.version), ("Trabajo", 2));
    let late = store.rename_project(id, 1, "Casa").await;
    assert!(matches!(late, Err(ProjectError::VersionConflict)));
    // The same name again, as after an answer that was lost.
    let same = store.rename_project(id, 1, "Trabajo").await.unwrap();
    assert_eq!(same, renamed);
    let names: Vec<_> = store.projects().await.unwrap();
    let names: Vec<_> = names.iter().map(|project| &*project.name).collect();
    assert_eq!(names, ["Personal", "Trabajo"]);
    let nobody = store.rename_project(Id::new(), 1, "x").await;
    assert!(matches!(nobody, Err(ProjectError::NotFound)));
}

#[tokio::test]
async fn names_have_a_limit() {
    let (_dir, store) = new_store();
    for (name, good) in [
        ("ñ".repeat(100), true),
        ("ñ".repeat(101), false),
        (" \n\t ".into(), false),
        (String::new(), false),
    ] {
        let made = store.create_project(Id::new(), &name).await;
        assert_eq!(made.is_ok(), good, "{name}");
        let chat = chat(&store, personal()).await;
        let renamed = store.rename_instance(chat.id, 1, &name).await;
        assert_eq!(renamed.is_ok(), good, "{name}");
    }
}

#[tokio::test]
async fn each_save_is_a_new_version() {
    let (_dir, store) = new_store();
    let first = store.instructions(personal()).await.unwrap();
    assert_eq!((first.version, first.body.as_str()), (0, ""));
    for (version, body) in [(0, "one"), (1, "two"), (2, "one"), (3, "")] {
        let saved = store.save_instructions(personal(), version, body).await;
        assert_eq!(saved.unwrap().version, version + 1);
    }
    let history = store.instructions_history(personal()).await.unwrap();
    let history: Vec<_> = history.iter().map(|v| (v.version, &*v.body)).collect();
    assert_eq!(history, [(4, ""), (3, "one"), (2, "two"), (1, "one")]);
    let change = |connection: &Connection| {
        Ok(connection.execute("UPDATE instruction_versions SET body = 'x'", [])?)
    };
    store.write(change).await.unwrap_err();
}

#[tokio::test]
async fn an_old_version_is_a_conflict() {
    let (_dir, store) = new_store();
    let save = |version, body: &'static str| store.save_instructions(personal(), version, body);
    save(0, "one").await.unwrap();
    for version in [0, 2] {
        let late = save(version, "two").await;
        assert!(matches!(late, Err(ProjectError::VersionConflict)));
    }
    // Saving the same text makes no version.
    assert_eq!(save(0, "one").await.unwrap().version, 1);
    assert_eq!(store.instructions(personal()).await.unwrap().body, "one");
    let nobody = store.save_instructions(Id::new(), 0, "x").await;
    assert!(matches!(nobody, Err(ProjectError::NotFound)));
    let nobody = store.instructions(Id::new()).await;
    assert!(matches!(nobody, Err(ProjectError::NotFound)));
}

#[tokio::test]
async fn the_limit_counts_characters() {
    let (_dir, store) = new_store();
    let long = store
        .save_instructions(personal(), 0, &"ñ".repeat(16_001))
        .await;
    assert!(matches!(long, Err(ProjectError::TooLong)));
    let good = store
        .save_instructions(personal(), 0, &"ñ".repeat(16_000))
        .await;
    assert_eq!(good.unwrap().version, 1);
}

#[tokio::test]
async fn each_project_sees_only_its_own() {
    let (_dir, store) = new_store();
    let other = project(&store, "Otro").await.id;
    let mut chats = Vec::new();
    for (id, text) in [(personal(), "mine"), (other, "other")] {
        store.save_instructions(id, 0, text).await.unwrap();
        let host = Host::parse(&format!("{text}.example.com")).unwrap();
        store.save_allowed_hosts(id, vec![host]).await.unwrap();
        chats.push(chat(&store, id).await);
    }
    for (place, (id, text)) in [(personal(), "mine"), (other, "other")].iter().enumerate() {
        assert_eq!(store.instructions(*id).await.unwrap().body, *text);
        assert_eq!(store.instructions_history(*id).await.unwrap().len(), 1);
        let hosts = store.allowed_hosts(*id).await.unwrap();
        assert_eq!(hosts[0].as_str(), format!("{text}.example.com"));
        let listed = store.instances(*id, None).await.unwrap().items;
        assert_eq!(listed, [chats[place].clone()]);
    }
}

#[tokio::test]
async fn a_change_of_instructions_is_in_the_audit() {
    let (dir, store) = new_store();
    let text = "INVENTED-PRIVATE-TEXT";
    store.save_instructions(personal(), 0, text).await.unwrap();
    store.close().await;
    let connection = Connection::open(dir.path().join("app.db")).unwrap();
    let sql = "SELECT action, object_id, hex(args_hash) FROM audit_log";
    let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
    let (action, id, hash): (String, String, String) = connection.query_row(sql, [], read).unwrap();
    assert_eq!(
        (action.as_str(), id.as_str()),
        ("instructions_saved", PERSONAL)
    );
    assert_eq!(hash.len(), 64);
    let shown = format!(
        "{:?}",
        store::Instructions {
            body: text.into(),
            ..Default::default()
        }
    );
    assert!(!shown.contains("INVENTED"));
}

#[tokio::test]
async fn a_conversation_can_be_renamed() {
    let (_dir, store) = new_store();
    let chat = chat(&store, personal()).await;
    assert_eq!(chat.version, 1);
    let named = store
        .rename_instance(chat.id, 1, " Mi  charla ")
        .await
        .unwrap();
    assert_eq!((named.title.as_str(), named.version), ("Mi charla", 2));
    assert_eq!(named.updated_at, chat.updated_at, "it stays in its place");
    let late = store.rename_instance(chat.id, 1, "x").await;
    assert!(matches!(late, Err(ConversationError::VersionConflict)));
    let nobody = store.rename_instance(Id::new(), 1, "x").await;
    assert!(matches!(nobody, Err(ConversationError::NotFound)));
    // The first message does not change it.
    let sent = store
        .start_turn(NewMessage::new(Id::new(), chat.id, "Hola".into()))
        .await;
    assert!(matches!(sent, Ok(Started::New { .. })));
    let found = store.instance(chat.id).await.unwrap().unwrap();
    assert_eq!(found.title, "Mi charla");
}

/// A database of milestone 2, with a conversation.
#[tokio::test]
async fn migration_5_keeps_every_conversation() {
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
    let chats = store.instances(personal(), None).await.unwrap().items;
    assert_eq!(chats.len(), 1);
    assert_eq!((chats[0].title.as_str(), chats[0].version), ("Hola", 1));
    let messages = store.messages(chats[0].id, None).await.unwrap().items;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].parts.len(), 2);
    let change =
        |connection: &Connection| Ok(connection.execute("UPDATE parts SET body = 'x'", [])?);
    let error = store.write(change).await.unwrap_err();
    assert!(error.to_string().contains("cannot be changed"), "{error}");
    let add = |connection: &Connection| {
        let sql = "INSERT INTO parts SELECT message_id, 9, type, origin, authority, untrusted,
                   private, body, NULL, NULL, NULL FROM parts LIMIT 1";
        Ok(connection.execute(sql, [])?)
    };
    let error = store.write(add).await.unwrap_err();
    assert!(error.to_string().contains("cannot be changed"), "{error}");
    let damaged = store.read(|connection| {
        let sql = "SELECT count(*) FROM pragma_foreign_key_check";
        Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?)
    });
    assert_eq!(damaged.await.unwrap(), 0);
    store.close().await;
}
