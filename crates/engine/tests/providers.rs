mod common;

use std::sync::Arc;

use common::{App, QUICK, turn_of};
use domain::{ErrorKind, Event, Id, Labels, PartKind, StopReason};
use engine::simulated::{Simulated, Step, end, reply};
use engine::{Engine, NewMessage, Refusal, SendError, Update, Updates};
use providers::{Providers, Sent};
use store::{Started, Status};

const CLAUDE: &str = "claude-opus-5-6";
const MISTRAL: &str = "mistral-large-4-0";

/// An app that also has Claude.
async fn two_providers() -> (App, Arc<Simulated>) {
    let mut app = App::new([]).await;
    let claude = Arc::new(Simulated::named("anthropic", "claude.v1"));
    let list = Providers::new(vec![app.model.clone(), claude.clone()]);
    app.engine = Engine::new(app.store.clone(), list, Updates::default());
    enable(&app).await;
    allow(&app, &["anthropic", "mistral"]).await;
    (app, claude)
}

async fn enable(app: &App) {
    let sql = "UPDATE models SET enabled = 1";
    let write = app
        .store
        .write(|connection| Ok(connection.execute(sql, [])?));
    write.await.unwrap();
}

async fn allow(app: &App, names: &[&str]) {
    let project = app.chat.project_id;
    let mut list = app.store.project_providers(project).await.unwrap();
    list.allowed = names.iter().map(ToString::to_string).collect();
    app.store.save_project_providers(list).await.unwrap();
}

async fn model(app: &App, name: &str) -> Id {
    let models = app.store.models().await.unwrap();
    models.iter().find(|model| model.name == name).unwrap().id
}

async fn try_ask(app: &App, name: &str, text: &str) -> Result<Started, SendError> {
    let mut message = NewMessage::new(Id::new(), app.chat.id, text.into());
    message.model_id = Some(model(app, name).await);
    app.engine.send(message).await
}

async fn ask(app: &App, name: &str, text: &str) {
    turn_of(try_ask(app, name, text).await);
    app.ended().await;
}

fn thinking(text: &str) -> Vec<Step> {
    let mut steps = vec![
        Step::Send(Event::PartStarted {
            position: 0,
            kind: PartKind::Reasoning,
        }),
        Step::Send(Event::PartDelta {
            position: 0,
            text: "HIDDEN".into(),
        }),
        Step::Send(Event::PartFinished { position: 0 }),
    ];
    steps.extend(reply(text, QUICK));
    steps
}

fn record(text: &str, same_start: bool) -> Sent {
    Sent::Replay {
        record: text.into(),
        same_start,
    }
}

#[tokio::test]
async fn each_model_uses_its_provider() {
    let (app, claude) = two_providers().await;
    ask(&app, MISTRAL, "One").await;
    ask(&app, CLAUDE, "Two").await;
    assert_eq!((app.calls(), claude.received().len()), (1, 1));
    let input = &claude.received()[0];
    assert_eq!(input.model, CLAUDE);
    assert_eq!(input.max_output, 32_768);
    assert_eq!(input.effort.as_deref(), Some("medium"));
    assert_eq!(app.model.received()[0].effort, None);
}

#[tokio::test]
async fn the_other_provider_gets_only_the_visible_text() {
    let (app, claude) = two_providers().await;
    app.model.next(thinking("Seen"));
    ask(&app, MISTRAL, "One").await;
    ask(&app, CLAUDE, "Two").await;
    let expected = [
        Sent::User("One".into()),
        Sent::Reply("Seen".into()),
        Sent::User("Two".into()),
    ];
    assert!(claude.received()[0].history == expected);
}

#[tokio::test]
async fn coming_back_uses_the_old_records() {
    let (app, claude) = two_providers().await;
    app.model.next(reply("First", QUICK));
    claude.next(reply("Second", QUICK));
    ask(&app, MISTRAL, "One").await;
    ask(&app, CLAUDE, "Two").await;
    ask(&app, MISTRAL, "Three").await;
    let expected = [
        Sent::User("One".into()),
        record("First", true),
        Sent::User("Two".into()),
        Sent::Reply("Second".into()),
        Sent::User("Three".into()),
    ];
    assert!(app.model.received()[1].history == expected);
}

#[tokio::test]
async fn new_instructions_mark_the_old_records() {
    let app = App::new([]).await;
    let project = app.chat.project_id;
    let texts = ["", "Speak French.", ""];
    for (version, text) in (0_u32..).zip(texts) {
        if version > 0 {
            let save = app.store.save_instructions(project, version - 1, text);
            save.await.unwrap();
        }
        app.model.next(reply("x", QUICK));
        app.send("Hola").await;
        app.ended().await;
    }
    app.send("Hola").await;
    app.ended().await;
    let starts = |input: &providers::CallInput| -> Vec<bool> {
        let start = |sent: &Sent| match sent {
            Sent::Replay { same_start, .. } => Some(*same_start),
            _ => None,
        };
        input.history.iter().filter_map(start).collect()
    };
    let received: Vec<_> = app.model.received().iter().map(starts).collect();
    // Going back to the first text is also a change.
    assert_eq!(
        received,
        [
            vec![],
            vec![false],
            vec![false, false],
            vec![false, false, true]
        ]
    );
}

#[tokio::test]
async fn a_refused_reply_is_not_sent_back() {
    let app = App::new([]).await;
    let mut refused = reply("Half of a", QUICK);
    refused.truncate(refused.len() - 2);
    refused.extend(end(StopReason::Refused));
    app.model.next(refused);
    app.send("One").await;
    let shown = app.ended().await;
    assert_eq!(common::shown(&shown[1]), "Half of a");
    app.send("Two").await;
    app.ended().await;
    let expected = [Sent::User("One".into()), Sent::User("Two".into())];
    assert!(app.model.received()[1].history == expected);
}

#[tokio::test]
async fn labels_survive_a_change_of_provider() {
    let (app, _claude) = two_providers().await;
    ask(&app, MISTRAL, "One").await;
    let sql = "UPDATE instances SET has_private = 1";
    let write = app
        .store
        .write(|connection| Ok(connection.execute(sql, [])?));
    write.await.unwrap();
    ask(&app, CLAUDE, "Two").await;
    let private = Labels {
        private: true,
        untrusted: false,
    };
    let messages = app.ended().await;
    assert_eq!(messages[3].parts[0].labels(), private);
}

#[tokio::test]
async fn a_model_without_adapter_says_so() {
    let app = App::new([]).await;
    enable(&app).await;
    // The text stays in the box of the user.
    let refused = try_ask(&app, CLAUDE, "Hola").await;
    assert!(matches!(refused, Err(SendError::ModelNotAvailable)));
    assert!(app.messages().await.is_empty());

    // One that was already saved can be tried again later.
    let turn = app.send("Hola").await;
    app.ended().await;
    let sql = "UPDATE instances SET model_id = (SELECT id FROM models WHERE name = ?1)";
    let write = app.store.write(|connection| {
        connection.execute("UPDATE turns SET status = 'failed'", [])?;
        Ok(connection.execute(sql, [CLAUDE])?)
    });
    write.await.unwrap();
    let refused = app.engine.retry(turn).await;
    assert!(matches!(refused, Err(SendError::ModelNotAvailable)));
    let messages = app.messages().await;
    assert_eq!((messages.len(), app.calls()), (2, 1));
    assert_eq!(messages[0].turn_status, Status::Failed);
}

#[tokio::test]
async fn a_provider_that_is_not_allowed_gets_nothing() {
    let (app, claude) = two_providers().await;
    allow(&app, &["mistral"]).await;
    // The text stays in the box of the user.
    let refused = try_ask(&app, CLAUDE, "Hola").await;
    assert!(matches!(refused, Err(SendError::ProviderNotAllowed)));
    assert!(app.messages().await.is_empty());

    allow(&app, &["anthropic", "mistral"]).await;
    claude.next(vec![Step::Fail(common::failure(ErrorKind::Auth))]);
    let turn = turn_of(try_ask(&app, CLAUDE, "Hola").await);
    app.ended().await;
    allow(&app, &["mistral"]).await;
    let refused = app.engine.retry(turn).await;
    assert!(matches!(refused, Err(SendError::ProviderNotAllowed)));
    assert_eq!((app.calls(), claude.received().len()), (0, 1));
}

/// With the real clock: a stopped one would not wait for the database.
#[tokio::test]
async fn taking_it_out_between_two_retries_stops_them() {
    let (app, claude) = two_providers().await;
    claude.next(vec![Step::Fail(common::failure(ErrorKind::Overloaded))]);
    let mut updates = app.engine.updates().subscribe();
    let turn = turn_of(try_ask(&app, CLAUDE, "Hola").await);
    while !matches!(updates.next().await, Update::CallFailed { .. }) {}
    allow(&app, &["mistral"]).await;
    let messages = app.ended().await;
    assert_eq!(messages[0].turn_status, Status::Failed);
    let refusal = app.engine.refusal(app.chat.id);
    assert_eq!(refusal, Some((turn, Refusal::ProviderNotAllowed)));
    assert_eq!(claude.received().len(), 1);
}

#[tokio::test]
async fn a_waiting_message_for_it_is_held() {
    let (app, claude) = two_providers().await;
    app.model.next(common::stuck("First"));
    let turn = app.send("One").await;
    app.wait_for_text("").await;
    let waits = try_ask(&app, CLAUDE, "Two").await;
    assert!(matches!(waits, Ok(Started::Waiting)));
    allow(&app, &["mistral"]).await;
    app.engine.stop(turn);
    app.ended().await;
    let waiting = app.store.waiting(app.chat.id).await.unwrap();
    assert!(waiting.len() == 1 && waiting[0].held);
    assert!(claude.received().is_empty());
}
