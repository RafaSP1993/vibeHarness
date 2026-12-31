use domain::{Id, Micros};
use store::{
    NewMessage, ProjectError, ProjectProviders, Setup, StartError, Started, Status, Store,
};
use tempfile::{TempDir, tempdir};

const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";
const MISTRAL: &str = "01980000-0000-7000-8000-000000000201";
const CLAUDE: &str = "01980000-0000-7000-8000-000000000211";

/// All the models can be chosen.
async fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    let sql = "UPDATE models SET enabled = 1";
    let write = store.write(|connection| Ok(connection.execute(sql, [])?));
    write.await.unwrap();
    (dir, store)
}

fn id(text: &str) -> Id {
    text.parse().unwrap()
}

async fn list(store: &Store, project: Id) -> ProjectProviders {
    store.project_providers(project).await.unwrap()
}

/// Saves over what there is now.
async fn save(
    store: &Store,
    project: Id,
    allowed: &[&str],
    fallback: Option<&str>,
) -> Result<ProjectProviders, ProjectError> {
    let new = ProjectProviders {
        allowed: allowed.iter().map(ToString::to_string).collect(),
        fallback: fallback.map(id),
        ..list(store, project).await
    };
    store.save_project_providers(new).await
}

async fn start(store: &Store, project: Id, model: &str) -> Result<store::Call, StartError> {
    let chat = store.create_instance(Id::new(), project, id(model));
    let message = NewMessage::new(Id::new(), chat.await.unwrap().id, "Hola".into());
    let Ok(Started::New { turn_id }) = store.send(message).await else {
        panic!("not sent");
    };
    let setup = Setup {
        model_id: id(model),
        prompt_version: 1,
        instruction_version: None,
    };
    let call = store.start_call(turn_id, Micros::ZERO, setup, None, store::now());
    let call = call.await;
    store.finish_turn(turn_id, Status::Failed).await.unwrap();
    call
}

#[tokio::test]
async fn existing_projects_only_have_mistral() {
    let (_dir, store) = new_store().await;
    let expected = ProjectProviders {
        project_id: id(PERSONAL),
        allowed: vec!["mistral".into()],
        fallback: None,
        version: 1,
    };
    assert_eq!(list(&store, id(PERSONAL)).await, expected);
    let missing = store.project_providers(Id::new()).await;
    assert!(matches!(missing, Err(ProjectError::NotFound)));
}

#[tokio::test]
async fn a_provider_that_is_not_allowed_has_no_call() {
    let (_dir, store) = new_store().await;
    let refused = start(&store, id(PERSONAL), CLAUDE).await;
    assert!(matches!(refused, Err(StartError::NotAllowed)));
    let sql = "SELECT (SELECT count(*) FROM model_calls) + (SELECT count(*) FROM spending)";
    let read =
        store.read(|connection| Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?));
    assert_eq!(read.await.unwrap(), 0, "nothing was saved or reserved");
    let _ = start(&store, id(PERSONAL), MISTRAL).await.unwrap();
}

#[tokio::test]
async fn each_project_has_its_own_list() {
    let (_dir, store) = new_store().await;
    let other = store.create_project(Id::new(), "Other").await.unwrap().id;
    let saved = save(&store, other, &["openai", "anthropic", "openai"], None).await;
    let saved = saved.unwrap();
    assert_eq!(saved.allowed, ["anthropic", "openai"]);
    assert_eq!(saved, list(&store, other).await);
    assert_eq!(list(&store, id(PERSONAL)).await.allowed, ["mistral"]);
    let _ = start(&store, other, CLAUDE).await.unwrap();
    let refused = start(&store, other, MISTRAL).await;
    assert!(matches!(refused, Err(StartError::NotAllowed)));
}

#[tokio::test]
async fn a_new_project_starts_with_the_default_ones() {
    let (_dir, store) = new_store().await;
    assert_eq!(store.default_providers().await.unwrap(), ["mistral"]);
    let before = store.create_project(Id::new(), "Before").await.unwrap().id;
    let new = vec!["anthropic".into(), "mistral".into()];
    store.save_default_providers(new.clone()).await.unwrap();
    assert_eq!(store.default_providers().await.unwrap(), new);
    let after = store.create_project(Id::new(), "After").await.unwrap().id;
    assert_eq!(list(&store, after).await.allowed, new);
    // Creating it again changes nothing.
    save(&store, after, &["mistral"], None).await.unwrap();
    store.create_project(after, "After").await.unwrap();
    for project in [before, after] {
        assert_eq!(list(&store, project).await.allowed, ["mistral"]);
    }
}

#[tokio::test]
async fn an_unknown_provider_is_refused() {
    let (_dir, store) = new_store().await;
    let refused = save(&store, id(PERSONAL), &["mistral", "invented"], None).await;
    assert!(matches!(refused, Err(ProjectError::Store(_))));
    let refused = store.save_default_providers(vec!["invented".into()]).await;
    assert!(refused.is_err());
    assert_eq!(list(&store, id(PERSONAL)).await.allowed, ["mistral"]);
    assert_eq!(store.default_providers().await.unwrap(), ["mistral"]);
}

#[tokio::test]
async fn an_old_screen_overwrites_nothing() {
    let (_dir, store) = new_store().await;
    let old = list(&store, id(PERSONAL)).await;
    let renamed = store.rename_project(id(PERSONAL), old.version, "New").await;
    let version = renamed.unwrap().version;
    let mut new = ProjectProviders {
        allowed: vec!["anthropic".into()],
        ..old
    };
    let refused = store.save_project_providers(new.clone()).await;
    assert!(matches!(refused, Err(ProjectError::VersionConflict)));
    new.version = version;
    let saved = store.save_project_providers(new).await.unwrap();
    assert_eq!(saved.version, version + 1);
    let refused = store.rename_project(id(PERSONAL), version, "Newer").await;
    assert!(matches!(refused, Err(ProjectError::VersionConflict)));
}

#[tokio::test]
async fn the_fallback_must_be_allowed() {
    let (_dir, store) = new_store().await;
    let project = id(PERSONAL);
    for fallback in [CLAUDE, PERSONAL] {
        let refused = save(&store, project, &["mistral"], Some(fallback)).await;
        assert!(matches!(refused, Err(ProjectError::FallbackNotAllowed)));
    }
    let both = ["anthropic", "mistral"];
    let saved = save(&store, project, &both, Some(CLAUDE)).await.unwrap();
    assert_eq!(saved.fallback, Some(id(CLAUDE)));
    // Taking its provider out also takes it out.
    let saved = save(&store, project, &["mistral"], Some(CLAUDE)).await;
    assert_eq!(saved.unwrap().fallback, None);
    assert_eq!(list(&store, project).await.fallback, None);
}

#[tokio::test]
async fn the_change_is_in_the_audit() {
    let (_dir, store) = new_store().await;
    let both = ["anthropic", "mistral"];
    save(&store, id(PERSONAL), &both, Some(CLAUDE))
        .await
        .unwrap();
    // The same again is not a change.
    save(&store, id(PERSONAL), &both, Some(CLAUDE))
        .await
        .unwrap();
    store
        .save_default_providers(vec!["openai".into()])
        .await
        .unwrap();
    let read = store.read(|connection| {
        let sql = "SELECT actor || ' ' || action || ' ' || object_id FROM audit_log ORDER BY seq";
        let mut statement = connection.prepare(sql)?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    });
    let expected = [
        format!("user providers_saved {PERSONAL} anthropic,mistral {CLAUDE}"),
        "user default_providers_saved openai".into(),
    ];
    assert_eq!(read.await.unwrap(), expected);
}

#[tokio::test]
async fn a_deleted_project_leaves_no_list() {
    let (_dir, store) = new_store().await;
    let other = store.create_project(Id::new(), "Other").await.unwrap().id;
    let _ = store.mark_project(other).await.unwrap();
    while store.delete_next_marked().await.unwrap() {}
    let sql = "SELECT count(*) FROM project_providers";
    let read =
        store.read(|connection| Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?));
    assert_eq!(read.await.unwrap(), 1);
}
