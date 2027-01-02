mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use domain::{Charged, ErrorKind, Id, PartBody};
use engine::simulated::{Step, reply};
use engine::{Engine, NewMessage, Refusal, Subscription, Update, Updates};
use providers::{Answer, CallInput, Provider, Providers, Stream};
use store::{Scope, Status, StoredMessage};
use tokio::time::timeout;

/// The updates until the turn ends.
async fn until_the_end(window: &mut Subscription, turn: Id) -> Vec<Update> {
    let mut updates = Vec::new();
    loop {
        let update = timeout(Duration::from_secs(20), window.next()).await;
        let update = update.expect("no more updates");
        let ends = matches!(
            update,
            Update::TurnChanged { turn_id, status, .. } if turn_id == turn && status != Status::Running
        );
        updates.push(update);
        if ends {
            return updates;
        }
    }
}

fn text(updates: &[Update]) -> Vec<&str> {
    let mut fragments = Vec::new();
    for update in updates {
        if let Update::PartDelta { text, .. } = update {
            fragments.push(text.0.as_str());
        }
    }
    fragments
}

#[tokio::test]
async fn a_turn_tells_its_news_in_order() {
    let app = App::new([reply("One two", QUICK)]).await;
    let mut window = app.engine.updates().subscribe();
    app.engine.updates().watch(window.id(), vec![app.chat.id]);
    let turn_id = app.send("Hola").await;
    let updates = until_the_end(&mut window, turn_id).await;
    assert_eq!(text(&updates).concat(), "One two");
    let message_id = app.messages().await[1].id;
    let instance_id = app.chat.id;
    let turn = |status| Update::TurnChanged {
        instance_id,
        turn_id,
        status,
        refusal: None,
    };
    assert_eq!(updates[0], turn(Status::Running));
    let call = Update::CallStarted {
        instance_id,
        turn_id,
        message_id,
    };
    assert_eq!(updates[1], call);
    let end = Update::CallFinished {
        instance_id,
        turn_id,
        message_id,
    };
    assert_eq!(updates[updates.len() - 2..], [end, turn(Status::Completed)]);
    assert_eq!(app.engine.updates().running(instance_id), None);
}

#[tokio::test]
async fn fragments_are_grouped() {
    // About half a second, in 100 pieces.
    let words = "x ".repeat(100);
    let app = App::new([reply(&words, Duration::from_millis(5))]).await;
    let mut window = app.engine.updates().subscribe();
    app.engine.updates().watch(window.id(), vec![app.chat.id]);
    let turn_id = app.send("Hola").await;
    let updates = until_the_end(&mut window, turn_id).await;
    let fragments = text(&updates);
    assert_eq!(fragments.concat(), words);
    assert!((3..50).contains(&fragments.len()), "{}", fragments.len());
}

#[tokio::test]
async fn text_arrives_while_the_model_is_silent() {
    let app = App::new([stuck("One")]).await;
    let mut window = app.engine.updates().subscribe();
    app.engine.updates().watch(window.id(), vec![app.chat.id]);
    app.send("Hola").await;
    let wait = async { while !matches!(window.next().await, Update::PartDelta { .. }) {} };
    timeout(SOON, wait).await.unwrap();
    let snapshot = app.engine.updates().running(app.chat.id).unwrap();
    assert_eq!(snapshot.next_fragment, 1);
}

#[tokio::test]
async fn a_failed_call_says_when_it_is_tried_again() {
    let fail = |kind| vec![Step::Fail(failure(kind))];
    let app = App::new([fail(ErrorKind::Overloaded), fail(ErrorKind::Auth)]).await;
    let mut window = app.engine.updates().subscribe();
    let turn_id = app.send("Hola").await;
    let updates = until_the_end(&mut window, turn_id).await;
    let failed = |update: &Update| match update {
        Update::CallFailed { kind, retry_in, .. } => Some((*kind, *retry_in)),
        _ => None,
    };
    let failed: Vec<_> = updates.iter().filter_map(failed).collect();
    let two = Some(Duration::from_secs(2));
    assert_eq!(
        failed,
        [(ErrorKind::Overloaded, two), (ErrorKind::Auth, None)]
    );
}

#[tokio::test]
async fn a_limit_says_why() {
    let app = App::new([]).await;
    app.limit(Some(1_000), None).await;
    let mut window = app.engine.updates().subscribe();
    let turn_id = app.send("Hola").await;
    let updates = until_the_end(&mut window, turn_id).await;
    let expected = Update::TurnChanged {
        instance_id: app.chat.id,
        turn_id,
        status: Status::Failed,
        refusal: Some(Refusal::Limit {
            scope: Scope::TurnCost,
            limit: 1_000,
            used: 0,
        }),
    };
    assert_eq!(updates.last(), Some(&expected));
}

#[tokio::test]
async fn the_warning_comes_once_at_80_and_100() {
    // Each one costs its highest, because the server does not say it.
    let mut unknown = failure(ErrorKind::InvalidRequest);
    unknown.charged = Charged::Unknown;
    let scripts = (0..12).map(|_| vec![Step::Fail(unknown.clone())]);
    let app = App::new(scripts).await;
    let mut window = app.engine.updates().subscribe();
    let warnings = |updates: &[Update]| -> Vec<u8> {
        let percent = |update: &Update| match update {
            Update::BudgetWarning { percent, .. } => Some(*percent),
            _ => None,
        };
        updates.iter().filter_map(percent).collect()
    };
    let turn_id = app.send("0").await;
    assert!(warnings(&until_the_end(&mut window, turn_id).await).is_empty());
    let one = app.messages().await[1].call.as_ref().unwrap().cost.get();

    // Ten more like the first one are not enough to go past it, and each is a bit more expensive.
    app.limit(None, Some(one * 10)).await;
    let mut seen = Vec::new();
    for number in 1..11 {
        let turn_id = app.send(&number.to_string()).await;
        seen.extend(warnings(&until_the_end(&mut window, turn_id).await));
    }
    assert_eq!(seen, [80, 100]);
}

#[tokio::test]
async fn a_closed_window_does_not_stop_the_turn() {
    let app = App::new([reply("One two", Duration::from_millis(50))]).await;
    let window = app.engine.updates().subscribe();
    app.engine.updates().watch(window.id(), vec![app.chat.id]);
    app.send("Hola").await;
    drop(window);
    assert_eq!(shown(&app.ended().await[1]), "One two");
}

#[tokio::test]
async fn a_turn_runs_from_its_start_to_its_end() {
    let retry = vec![Step::Fail(failure(ErrorKind::Overloaded))];
    let app = App::new([retry]).await;
    let mut window = app.engine.updates().subscribe();
    let turn_id = app.send("Hola").await;
    loop {
        // Also between two calls.
        assert!(app.engine.is_running(app.chat.id));
        if let Update::CallFailed { .. } = window.next().await {
            break;
        }
    }
    assert!(app.engine.updates().running(app.chat.id).is_none());
    assert!(app.engine.is_running(app.chat.id));
    app.engine.stop(turn_id);
    until_the_end(&mut window, turn_id).await;
    assert!(!app.engine.is_running(app.chat.id));
}

#[tokio::test]
async fn the_reason_of_a_refusal_is_kept_until_the_next_turn() {
    let app = App::new([]).await;
    let mut window = app.engine.updates().subscribe();
    app.limit(None, Some(0)).await;
    let turn_id = app.send("Hola").await;
    until_the_end(&mut window, turn_id).await;
    let (turn, refusal) = app.engine.refusal(app.chat.id).unwrap();
    assert_eq!(turn, turn_id);
    assert!(matches!(
        refusal,
        Refusal::Limit {
            scope: Scope::DayCost,
            ..
        }
    ));
    app.limit(None, None).await;
    app.engine.retry(turn_id, None).await.unwrap();
    assert!(app.engine.refusal(app.chat.id).is_none());
}

struct Broken;

impl Provider for Broken {
    fn id(&self) -> &'static str {
        "mistral"
    }

    fn format(&self) -> &'static str {
        "broken"
    }

    fn call(&self, _: CallInput) -> Answer<'_, Box<dyn Stream>> {
        Box::pin(async { panic!("a mistake in the program") })
    }
}

#[tokio::test]
async fn a_panic_leaves_no_reply_behind() {
    let app = App::new([]).await;
    let engine = Engine::new(
        app.store.clone(),
        Providers::new(vec![Arc::new(Broken)]),
        Updates::default(),
    );
    let mut window = engine.updates().subscribe();
    let message = NewMessage::new(Id::new(), app.chat.id, "Hola".into());
    let turn_id = turn_of(engine.send(message).await);
    until_the_end(&mut window, turn_id).await;
    assert!(engine.updates().running(app.chat.id).is_none());
    assert!(!engine.is_running(app.chat.id));
}

#[tokio::test]
async fn the_saved_text_is_never_newer_than_the_live_one() {
    let long = "word ".repeat(3_000);
    let app = App::new([reply(&long, QUICK)]).await;
    app.send("Hola").await;
    let mut compared = 0;
    while compared < 50 {
        let saved = app.messages().await.get(1).map(shown).unwrap_or_default();
        let Some(live) = app.engine.updates().running(app.chat.id) else {
            continue;
        };
        let PartBody::Text(text) = live
            .parts
            .first()
            .cloned()
            .unwrap_or(PartBody::Text(String::new()))
        else {
            panic!("another kind");
        };
        assert!(text.len() >= saved.len());
        compared += usize::from(!saved.is_empty());
    }
}

/// Many at once, so that some read falls between the two.
#[tokio::test(flavor = "multi_thread")]
async fn the_reason_is_there_as_soon_as_the_turn_ends() {
    let app = App::new([]).await;
    app.limit(None, Some(0)).await;
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..30 {
        let (engine, store) = (app.engine.clone(), app.store.clone());
        let chat = new_chat(&store).await;
        tasks.spawn(async move {
            for _ in 0..10 {
                let message = NewMessage::new(Id::new(), chat.id, "Hola".into());
                let turn = turn_of(engine.send(message).await);
                let running = |message: &StoredMessage| message.turn_status == Status::Running;
                while messages(&store, &chat).await.iter().any(running) {}
                let refusal = engine.refusal(chat.id);
                assert_eq!(refusal.map(|(id, _)| id), Some(turn));
            }
        });
    }
    tasks.join_all().await;
}
