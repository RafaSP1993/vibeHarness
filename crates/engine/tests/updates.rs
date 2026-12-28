mod common;

use std::time::Duration;

use common::*;
use domain::{Charged, ErrorKind, Id};
use engine::simulated::{Step, reply};
use engine::{Refusal, Subscription, Update};
use store::{Scope, Status};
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
    timeout(Duration::from_millis(500), wait).await.unwrap();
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
