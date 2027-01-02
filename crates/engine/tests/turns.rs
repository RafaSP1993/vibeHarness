mod common;

use std::time::Duration;

use domain::{Charged, ErrorKind, Event, Id, Labels, PartBody, PartKind, StopReason};
use engine::simulated::{Step, end, reply};
use engine::{MAX_MESSAGE, NewMessage, SendError};
use providers::Sent;
use store::{ConversationError, Started, Status, Store};
use tokio::time::{Instant, sleep, timeout};

use common::*;

#[tokio::test]
async fn a_message_gets_its_reply() {
    let app = App::new([reply("One two", QUICK)]).await;
    let turn_id = app.send("Hola").await;
    let messages = app.ended().await;
    assert_eq!(messages.len(), 2);
    assert_eq!(
        (messages[0].turn_id, shown(&messages[0])),
        (turn_id, "Hola".into())
    );
    assert_eq!(messages[1].turn_status, Status::Completed);
    assert!(messages[1].complete);
    assert_eq!(shown(&messages[1]), "One two");
    let call = messages[1].call.as_ref().unwrap();
    assert_eq!(call.status, Status::Completed);
    assert_eq!(call.stop_reason, Some(StopReason::Completed));
    // Counted also without limits.
    assert_eq!((call.cost.get(), call.cost_is_maximum), (COST, false));
    assert!(call.first_token_at.unwrap() >= call.started_at);

    // The next call has all the conversation.
    app.send("Again").await;
    app.ended().await;
    let input = &app.model.received()[1];
    assert_eq!(input.model, "mistral-large-4-0");
    assert_eq!(input.instance_id, app.chat.id);
    let expected = [
        Sent::User("Hola".into()),
        Sent::Replay {
            record: b"One two".to_vec(),
            same_start: true,
        },
        Sent::User("Again".into()),
    ];
    assert!(input.history == expected);
}

#[tokio::test]
async fn a_reply_is_saved_as_it_arrives() {
    let app = App::new([stuck("One")]).await;
    let start = Instant::now();
    app.send("Hola").await;
    app.wait_for_text("One").await;
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(app.messages().await[1].turn_status, Status::Running);
}

#[tokio::test]
async fn stopping_keeps_the_text() {
    let app = App::new([stuck("One")]).await;
    let turn_id = app.send("Hola").await;
    // It is not saved yet.
    app.wait_for_live("One").await;
    app.engine.stop(turn_id);
    let messages = timeout(SOON, app.ended()).await.unwrap();
    assert_eq!(messages[1].turn_status, Status::Stopped);
    assert!(!messages[1].complete);
    assert_eq!(shown(&messages[1]), "One");
    let call = messages[1].call.as_ref().unwrap();
    assert_eq!(call.status, Status::Stopped);
    assert!(call.cost_is_maximum);
    // It had already ended.
    app.engine.stop(turn_id);
    app.engine.stop(Id::new());
}

#[tokio::test]
async fn trying_again_does_not_send_the_cut_reply() {
    let mut twice = reply("Zero", QUICK);
    twice.insert(1, Step::Wait(QUICK));
    let app = App::new([twice, stuck("One"), reply("Two", QUICK)]).await;
    app.send("a").await;
    app.ended().await;
    let turn_id = app.send("b").await;
    app.wait_for_live("One").await;
    app.engine.stop(turn_id);
    app.ended().await;
    app.engine.retry(turn_id, None).await.unwrap();
    assert_eq!(shown(app.ended().await.last().unwrap()), "Two");
    let expected = [
        Sent::User("a".into()),
        Sent::Replay {
            record: b"Zero".to_vec(),
            same_start: true,
        },
        Sent::User("b".into()),
    ];
    assert!(app.model.received()[2].history == expected);
}

/// Makes the database refuse an update, until the trigger is deleted.
async fn sql(store: &Store, text: &'static str) {
    let work = store.write(move |connection| Ok(connection.execute_batch(text)?));
    work.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_turn_ends_when_the_disk_works_again() {
    let app = App::new([reply("One", QUICK)]).await;
    sql(
        &app.store,
        "CREATE TRIGGER full BEFORE UPDATE OF status ON turns
                     BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .await;
    let turn_id = app.send("Hola").await;
    for _ in 0..60 {
        sleep(Duration::from_secs(1)).await;
        app.messages().await;
    }
    assert_eq!(app.messages().await[0].turn_status, Status::Running);
    sql(&app.store, "DROP TRIGGER full").await;
    assert_eq!(app.ended().await[1].turn_status, Status::Completed);
    app.engine.stop(turn_id);
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_was_not_saved_is_not_a_success() {
    let app = App::new([reply("One", QUICK), reply("Two", QUICK)]).await;
    sql(
        &app.store,
        "CREATE TRIGGER full BEFORE INSERT ON replay_records
                     BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .await;
    let turn_id = app.send("Hola").await;
    assert_eq!(app.ended().await[0].turn_status, Status::Failed);
    sql(&app.store, "DROP TRIGGER full").await;
    app.engine.retry(turn_id, None).await.unwrap();
    assert_eq!(app.ended().await[0].turn_status, Status::Completed);
}

/// Slower than the time between saves.
#[tokio::test]
async fn a_slow_reply_ends() {
    let app = App::new([reply("One two", Duration::from_millis(1_200))]).await;
    app.send("Hola").await;
    let ended = timeout(Duration::from_secs(10), app.ended()).await;
    assert_eq!(shown(&ended.expect("it never ends")[1]), "One two");
}

#[tokio::test]
async fn stopping_before_the_answer_ends_it() {
    let app = App::new([vec![Step::Wait(LONG)]]).await;
    let turn_id = app.send("Hola").await;
    app.engine.stop(turn_id);
    let messages = timeout(SOON, app.ended()).await.unwrap();
    assert_eq!(messages[0].turn_status, Status::Stopped);
}

#[tokio::test]
async fn stopping_as_it_ends_gives_one_state() {
    for wait in 0..25 {
        let app = App::new([reply("One two three", QUICK)]).await;
        let turn_id = app.send("Hola").await;
        sleep(Duration::from_millis(wait)).await;
        app.engine.stop(turn_id);
        let messages = app.ended().await;
        let Some(call) = messages.get(1).and_then(|reply| reply.call.as_ref()) else {
            assert_eq!(messages[0].turn_status, Status::Stopped);
            continue;
        };
        assert!(matches!(call.status, Status::Completed | Status::Stopped));
        assert_eq!(call.status, messages[0].turn_status);
        assert_eq!(messages[1].complete, call.status == Status::Completed);
        let total = "SELECT count(*), sum(cost) FROM spending";
        let total = app.store.read(move |connection| {
            Ok(connection.query_row(total, [], |row| Ok((row.get(0)?, row.get(1)?)))?)
        });
        assert_eq!(total.await.unwrap(), (1, call.cost.get()));
    }
}

#[tokio::test]
async fn the_limit_stops_the_call_before_it_leaves() {
    let app = App::new([]).await;
    app.limit(Some(1_000), None).await;
    let turn_id = app.send("Hola").await;
    let messages = app.ended().await;
    assert_eq!(
        (messages.len(), messages[0].turn_status),
        (1, Status::Failed)
    );
    assert_eq!(app.calls(), 0);
    // With a higher limit, it can be tried again.
    app.limit(None, None).await;
    app.engine.retry(turn_id, None).await.unwrap();
    assert_eq!(app.ended().await[1].turn_status, Status::Completed);
}

#[tokio::test(start_paused = true)]
async fn the_day_limit_also_stops_a_retry() {
    let mut unknown = failure(ErrorKind::Overloaded);
    unknown.charged = Charged::Unknown;
    let app = App::new([vec![Step::Fail(unknown)]]).await;
    // Enough for one call, but not for two.
    app.limit(None, Some(60_000)).await;
    app.send("Hola").await;
    let messages = app.ended().await;
    assert_eq!(messages[0].turn_status, Status::Failed);
    assert_eq!(app.calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn temporary_errors_are_retried_twice() {
    for kind in [
        ErrorKind::RateLimit,
        ErrorKind::Overloaded,
        ErrorKind::Timeout,
        ErrorKind::Network,
    ] {
        let fail = || vec![Step::Fail(failure(kind))];
        let app = App::new([fail(), fail(), reply("One", QUICK)]).await;
        let start = Instant::now();
        app.send("Hola").await;
        let messages = app.ended().await;
        assert_eq!(shown(messages.last().unwrap()), "One");
        assert_eq!(messages[0].turn_status, Status::Completed);
        assert!(start.elapsed() >= Duration::from_secs(6));
        assert_eq!(app.calls(), 3);

        let app = App::new([fail(), fail(), fail()]).await;
        app.send("Hola").await;
        let messages = app.ended().await;
        assert_eq!(messages[0].turn_status, Status::Failed);
        let call = messages.last().unwrap().call.as_ref().unwrap();
        assert_eq!((call.error, call.cost.get()), (Some(kind), 0));
        assert_eq!(app.calls(), 3);
    }
}

#[tokio::test(start_paused = true)]
async fn other_errors_are_not_retried() {
    for kind in [
        ErrorKind::Auth,
        ErrorKind::Billing,
        ErrorKind::ContextTooLong,
        ErrorKind::InvalidRequest,
        ErrorKind::ContentPolicy,
    ] {
        let app = App::new([vec![Step::Fail(failure(kind))]]).await;
        app.send("Hola").await;
        assert_eq!(app.ended().await[0].turn_status, Status::Failed);
        assert_eq!(app.calls(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_started_is_not_retried() {
    let mut script = reply("One", QUICK);
    script.truncate(3);
    script.push(Step::Fail(failure(ErrorKind::Network)));
    let app = App::new([script]).await;
    app.send("Hola").await;
    let messages = app.ended().await;
    assert_eq!(messages[1].turn_status, Status::Failed);
    assert_eq!(shown(&messages[1]), "One");
    assert_eq!(app.calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn retry_after_is_respected() {
    for (asked, expected) in [(30, 30), (3_600, 60)] {
        let mut error = failure(ErrorKind::RateLimit);
        error.retry_after = Some(Duration::from_secs(asked));
        let app = App::new([vec![Step::Fail(error)], reply("One", QUICK)]).await;
        let start = Instant::now();
        app.send("Hola").await;
        app.ended().await;
        let waited = start.elapsed().as_secs();
        assert!((expected..expected + 5).contains(&waited), "{waited}");
    }
}

#[tokio::test]
async fn stopping_ends_the_wait_too() {
    let mut error = failure(ErrorKind::RateLimit);
    error.retry_after = Some(Duration::from_secs(60));
    let app = App::new([vec![Step::Fail(error)]]).await;
    let turn_id = app.send("Hola").await;
    let failed = async {
        // The call has ended, and its turn waits for the next one.
        while app.messages().await.get(1).is_none_or(|reply| {
            let call = reply.call.as_ref().unwrap();
            call.status == Status::Running
        }) {
            pause().await;
        }
    };
    timeout(SOON, failed).await.unwrap();
    app.engine.stop(turn_id);
    let messages = timeout(SOON, app.ended()).await.unwrap();
    assert_eq!(messages[0].turn_status, Status::Stopped);
    assert_eq!(app.calls(), 1);
}

#[tokio::test]
async fn only_reasoning_until_the_limit_says_it_was_cut() {
    let mut script = vec![
        Step::Send(Event::PartStarted {
            position: 0,
            kind: PartKind::Reasoning,
        }),
        Step::Send(Event::PartDelta {
            position: 0,
            text: "Mmm".into(),
        }),
        Step::Send(Event::PartFinished { position: 0 }),
    ];
    script.extend(end(StopReason::MaxOutput));
    let app = App::new([script]).await;
    app.send("Hola").await;
    let messages = app.ended().await;
    assert_eq!(
        messages[1].parts[0].body(),
        &PartBody::Reasoning("Mmm".into())
    );
    let call = messages[1].call.as_ref().unwrap();
    assert_eq!(call.stop_reason, Some(StopReason::MaxOutput));
    assert_eq!(messages[1].turn_status, Status::Completed);
}

#[tokio::test]
async fn an_unknown_end_is_not_a_success() {
    for reason in [StopReason::Other, StopReason::Error, StopReason::ToolCalls] {
        let mut script = reply("One", QUICK);
        script.truncate(4);
        script.extend(end(reason));
        let app = App::new([script]).await;
        app.send("Hola").await;
        let messages = app.ended().await;
        assert_eq!(messages[1].turn_status, Status::Failed);
        assert_eq!(messages[1].call.as_ref().unwrap().stop_reason, Some(reason));
        assert_eq!(shown(&messages[1]), "One");
        assert_eq!(app.calls(), 1);
    }
}

#[tokio::test]
async fn labels_pass_to_the_reply() {
    let app = App::new([]).await;
    let mark = "UPDATE instances SET has_untrusted = 1";
    app.store
        .write(move |connection| Ok(connection.execute(mark, [])?))
        .await
        .unwrap();
    app.send("Hola").await;
    let expected = Labels {
        private: false,
        untrusted: true,
    };
    assert_eq!(app.ended().await[1].parts[0].labels(), expected);
}

#[tokio::test]
async fn what_does_not_fit_is_refused_before_saving() {
    let app = App::new([]).await;
    for text in ["", " \n", &"x".repeat(MAX_MESSAGE + 1)] {
        assert!(matches!(app.try_send(text).await, Err(SendError::Invalid)));
    }
    let small = "UPDATE models SET context_window = 20000";
    app.store
        .write(move |connection| Ok(connection.execute(small, [])?))
        .await
        .unwrap();
    let error = app.try_send(&"x".repeat(5_000)).await;
    assert!(matches!(error, Err(SendError::ContextTooLarge)));
    assert!(app.messages().await.is_empty());

    // The same one again was already accepted.
    let id = Id::new();
    let message = || NewMessage::new(id, app.chat.id, "x".repeat(1_500));
    let turn_id = turn_of(app.engine.send(message()).await);
    app.ended().await;
    let again = app.engine.send(message()).await.unwrap();
    assert_eq!(again, Started::Repeated { turn_id });
}

#[tokio::test]
async fn one_turn_at_a_time() {
    let app = App::new([stuck("One")]).await;
    let turn_id = app.send("Hola").await;
    assert_eq!(app.try_send("Again").await.unwrap(), Started::Waiting);
    let running = app.engine.retry(turn_id, None).await;
    assert!(matches!(
        running,
        Err(SendError::Conversation(ConversationError::Running))
    ));
}

#[tokio::test]
async fn the_same_message_is_sent_once() {
    let app = App::new([]).await;
    let id = Id::new();
    let message = || NewMessage::new(id, app.chat.id, "Hola".into());
    let turn_id = turn_of(app.engine.send(message()).await);
    let again = app.engine.send(message()).await.unwrap();
    assert_eq!(again, Started::Repeated { turn_id });
    app.ended().await;
    assert_eq!(app.calls(), 1);
}

#[tokio::test]
async fn closing_the_app_saves_the_text() {
    let app = App::new([stuck("One")]).await;
    app.send("Hola").await;
    app.wait_for_live("One").await;
    timeout(SOON, app.engine.shut_down()).await.unwrap();
    let messages = app.messages().await;
    assert_eq!(messages[1].turn_status, Status::Interrupted);
    assert_eq!(shown(&messages[1]), "One");
    assert!(matches!(app.try_send("x").await, Err(SendError::Closing)));
}

#[tokio::test]
async fn twenty_conversations_reply_at_once() {
    let app = App::new([]).await;
    let mut chats = Vec::new();
    for number in 0..20 {
        let chat = new_chat(&app.store).await;
        let message = NewMessage::new(Id::new(), chat.id, format!("number {number}"));
        turn_of(app.engine.send(message).await);
        chats.push(chat);
    }
    for (number, chat) in chats.iter().enumerate() {
        let messages = ended(&app.store, chat).await;
        assert_eq!(messages[1].turn_status, Status::Completed);
        assert!(shown(&messages[1]).ends_with(&format!("number {number}")));
    }
}
