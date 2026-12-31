mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{
    App, CLAUDE, LONG, MISTRAL, QUICK, allow, ask, failure, model, shown, try_ask, turn_of,
    two_providers,
};
use domain::{Charged, ErrorKind};
use engine::Update;
use engine::simulated::{Simulated, Step, reply};
use providers::{CallInput, Sent};
use store::{Status, StoredMessage};
use tokio::time::{Instant, advance};

fn fail(kind: ErrorKind) -> Vec<Step> {
    vec![Step::Fail(failure(kind))]
}

fn fail_times(model: &Simulated, times: usize, kind: ErrorKind) {
    for _ in 0..times {
        model.next(fail(kind));
    }
}

async fn set_fallback(app: &App, name: &str) {
    let fallback = model(app, name).await;
    let mut list = (app.store.project_providers(app.chat.project_id).await).unwrap();
    list.fallback = Some(fallback);
    app.store.save_project_providers(list).await.unwrap();
}

/// Conversations with Claude, and Mistral if it is down.
async fn with_fallback() -> (App, Arc<Simulated>) {
    let (app, claude) = two_providers().await;
    set_fallback(&app, MISTRAL).await;
    (app, claude)
}

/// The error of each call, and the model that it replaces.
fn calls(messages: &[StoredMessage]) -> Vec<(Option<ErrorKind>, Option<String>)> {
    let calls = messages.iter().filter_map(|message| message.call.clone());
    calls.map(|call| (call.error, call.fallback_from)).collect()
}

fn counts(app: &App, claude: &Simulated) -> (usize, usize) {
    (claude.received().len(), app.calls())
}

#[tokio::test(start_paused = true)]
async fn without_a_fallback_nothing_changes() {
    let (app, claude) = two_providers().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(app.messages().await[0].turn_status, Status::Failed);
    assert_eq!(counts(&app, &claude), (3, 0));
}

#[tokio::test(start_paused = true)]
async fn the_fallback_answers_after_the_retries() {
    for kind in [
        ErrorKind::RateLimit,
        ErrorKind::Overloaded,
        ErrorKind::Timeout,
        ErrorKind::Network,
    ] {
        let (app, claude) = with_fallback().await;
        fail_times(&claude, 3, kind);
        app.model.next(reply("From Mistral", QUICK));
        let mut updates = app.engine.updates().subscribe();
        let turn = turn_of(try_ask(&app, CLAUDE, "Hola").await);
        let messages = app.ended().await;
        assert_eq!(messages[0].turn_status, Status::Completed);
        assert_eq!(shown(messages.last().unwrap()), "From Mistral");
        assert_eq!(counts(&app, &claude), (3, 1));
        let failed = (Some(kind), None);
        let answered = (None, Some("Claude Opus 5.6".into()));
        let expected = [failed.clone(), failed.clone(), failed, answered];
        assert_eq!(calls(&messages), expected);
        let expected = Update::FallbackStarted {
            instance_id: app.chat.id,
            turn_id: turn,
            from: model(&app, CLAUDE).await,
            to: model(&app, MISTRAL).await,
            kind,
        };
        while updates.next().await != expected {}
    }
}

#[tokio::test(start_paused = true)]
async fn the_fallback_is_used_once() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    fail_times(&app.model, 3, ErrorKind::Network);
    ask(&app, CLAUDE, "Hola").await;
    let messages = app.messages().await;
    assert_eq!(messages[0].turn_status, Status::Failed);
    assert_eq!(counts(&app, &claude), (3, 3));
    // Both errors are saved, and it is clear which one was first.
    let calls = calls(&messages);
    assert_eq!(calls[2], (Some(ErrorKind::Overloaded), None));
    let name = Some("Claude Opus 5.6".into());
    assert_eq!(calls[5], (Some(ErrorKind::Network), name));
}

#[tokio::test(start_paused = true)]
async fn a_refusal_never_changes_the_provider() {
    for kind in [
        ErrorKind::Auth,
        ErrorKind::Billing,
        ErrorKind::ContextTooLong,
        ErrorKind::ContentPolicy,
        ErrorKind::InvalidRequest,
    ] {
        let (app, claude) = with_fallback().await;
        claude.next(fail(kind));
        ask(&app, CLAUDE, "Hola").await;
        assert_eq!(app.messages().await[0].turn_status, Status::Failed);
        assert_eq!(counts(&app, &claude), (1, 0));
    }
    let (app, claude) = with_fallback().await;
    claude.next(engine::simulated::end(domain::StopReason::Refused).into());
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(counts(&app, &claude), (1, 0));
}

#[tokio::test]
async fn the_fallback_obeys_the_project() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    let mut updates = app.engine.updates().subscribe();
    turn_of(try_ask(&app, CLAUDE, "Hola").await);
    while !matches!(updates.next().await, Update::CallFailed { .. }) {}
    allow(&app, &["anthropic"]).await;
    let messages = app.ended().await;
    assert_eq!(messages[0].turn_status, Status::Failed);
    assert_eq!(counts(&app, &claude), (3, 0));
}

#[tokio::test(start_paused = true)]
async fn the_fallback_obeys_the_limits() {
    let (app, claude) = with_fallback().await;
    let mut unknown = failure(ErrorKind::Overloaded);
    unknown.charged = Charged::Unknown;
    claude.next(vec![Step::Fail(unknown)]);
    // Enough for one call of Claude, and for nothing more.
    app.limit(None, Some(700_000)).await;
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(app.messages().await[0].turn_status, Status::Failed);
    assert_eq!(counts(&app, &claude), (1, 0));

    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    let sql = "UPDATE model_prices SET output = 900000000 WHERE model_id =
                   (SELECT id FROM models WHERE name = ?1)";
    let write = app
        .store
        .write(|connection| Ok(connection.execute(sql, [MISTRAL])?));
    write.await.unwrap();
    app.limit(None, Some(2_000_000)).await;
    ask(&app, CLAUDE, "Hola").await;
    // The user sees the error of the first model, not a limit.
    assert_eq!(app.messages().await[0].turn_status, Status::Failed);
    assert_eq!(app.engine.refusal(app.chat.id), None);
    assert_eq!(counts(&app, &claude), (3, 0));
}

#[tokio::test(start_paused = true)]
async fn a_fallback_where_it_does_not_fit_is_not_used() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    let sql = "UPDATE models SET context_window = 1000 WHERE name = ?1";
    let write = app
        .store
        .write(|connection| Ok(connection.execute(sql, [MISTRAL])?));
    write.await.unwrap();
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(app.messages().await[0].turn_status, Status::Failed);
    assert_eq!(counts(&app, &claude), (3, 0));
}

#[tokio::test(start_paused = true)]
async fn the_conversation_keeps_its_model() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    app.model.next(reply("From Mistral", QUICK));
    ask(&app, CLAUDE, "One").await;
    app.send("Two").await;
    app.ended().await;
    assert_eq!(counts(&app, &claude), (4, 1));
    let expected = [
        Sent::User("One".into()),
        Sent::Reply("From Mistral".into()),
        Sent::User("Two".into()),
    ];
    assert!(claude.received()[3].history == expected);
}

#[tokio::test(start_paused = true)]
async fn five_failures_skip_the_retries_for_a_minute() {
    let (app, claude) = two_providers().await;
    let expected = [3, 5, 6];
    fail_times(&claude, 6, ErrorKind::Overloaded);
    for calls in expected {
        ask(&app, CLAUDE, "Hola").await;
        assert_eq!(claude.received().len(), calls);
    }
    advance(Duration::from_secs(61)).await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(claude.received().len(), 9);
}

#[tokio::test(start_paused = true)]
async fn one_that_works_clears_the_failures() {
    let (app, claude) = two_providers().await;
    fail_times(&claude, 3, ErrorKind::Network);
    ask(&app, CLAUDE, "Hola").await;
    ask(&app, CLAUDE, "Hola").await;
    fail_times(&claude, 3, ErrorKind::Network);
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(claude.received().len(), 7);

    // Too many requests, or a bad key, do not say that it is down.
    let (app, claude) = two_providers().await;
    fail_times(&claude, 6, ErrorKind::RateLimit);
    ask(&app, CLAUDE, "Hola").await;
    ask(&app, CLAUDE, "Hola").await;
    assert_eq!(claude.received().len(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_message_of_the_user_always_tries() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 6, ErrorKind::Timeout);
    ask(&app, CLAUDE, "One").await;
    ask(&app, CLAUDE, "Two").await;
    assert_eq!(counts(&app, &claude), (5, 2));
    // It is down: one try, and the fallback without waiting.
    let start = Instant::now();
    ask(&app, CLAUDE, "Three").await;
    assert_eq!(counts(&app, &claude), (6, 3));
    assert!(start.elapsed() < Duration::from_secs(2));
    ask(&app, CLAUDE, "Four").await;
    assert_eq!(counts(&app, &claude), (7, 3));
}

fn has_records(input: &CallInput) -> bool {
    let record = |sent: &Sent| matches!(sent, Sent::Replay { .. });
    input.history.iter().any(record)
}

#[tokio::test(start_paused = true)]
async fn an_invalid_record_does_not_block_the_conversation() {
    let (app, claude) = with_fallback().await;
    claude.next(reply("First", QUICK));
    ask(&app, CLAUDE, "One").await;
    claude.next(fail(ErrorKind::InvalidRequest));
    claude.next(reply("Second", QUICK));
    ask(&app, CLAUDE, "Two").await;
    let received = claude.received();
    let records: Vec<_> = received.iter().map(has_records).collect();
    assert_eq!(records, [false, true, false]);
    let expected = [
        Sent::User("One".into()),
        Sent::Reply("First".into()),
        Sent::User("Two".into()),
    ];
    assert!(received[2].history == expected);
    assert_eq!(app.messages().await[2].turn_status, Status::Completed);

    // Only once, and never if it may have cost money.
    fail_times(&claude, 2, ErrorKind::InvalidRequest);
    ask(&app, CLAUDE, "Three").await;
    assert_eq!(counts(&app, &claude), (5, 0));
    let mut charged = failure(ErrorKind::InvalidRequest);
    charged.charged = Charged::Unknown;
    claude.next(vec![Step::Fail(charged)]);
    ask(&app, CLAUDE, "Four").await;
    assert_eq!(counts(&app, &claude), (6, 0));
}

#[tokio::test(start_paused = true)]
async fn stop_also_stops_the_fallback() {
    let (app, claude) = with_fallback().await;
    fail_times(&claude, 3, ErrorKind::Overloaded);
    app.model.next(vec![Step::Wait(LONG)]);
    let mut updates = app.engine.updates().subscribe();
    let turn = turn_of(try_ask(&app, CLAUDE, "Hola").await);
    while !matches!(updates.next().await, Update::FallbackStarted { .. }) {}
    app.engine.stop(turn);
    assert_eq!(app.ended().await[0].turn_status, Status::Stopped);
    assert_eq!(claude.received().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn text_that_arrived_is_never_replaced() {
    let (app, claude) = with_fallback().await;
    let mut cut = reply("Half", QUICK);
    cut.truncate(3);
    cut.extend(fail(ErrorKind::Network));
    claude.next(cut);
    ask(&app, CLAUDE, "Hola").await;
    let messages = app.messages().await;
    assert_eq!(messages[0].turn_status, Status::Failed);
    assert_eq!(shown(&messages[1]), "Half");
    assert_eq!(counts(&app, &claude), (1, 0));
}
