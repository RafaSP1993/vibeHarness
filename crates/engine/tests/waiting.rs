//! Messages written while the model answers.

mod common;

use std::time::Duration;

use domain::{ErrorKind, Id, PartBody, QuoteRange};
use engine::simulated::{Step, reply};
use engine::{NewMessage, SendError, Update};
use providers::Sent;
use store::{ConversationError, Started, Status, Store, StoredMessage, Waiting};
use tokio::time::{sleep, timeout};

use common::*;

/// Sends a message that has to wait.
async fn wait(app: &App, text: &str) -> Id {
    let id = Id::new();
    let message = NewMessage::new(id, app.chat.id, text.into());
    let sent = app.engine.send(message).await;
    assert_eq!(sent.unwrap(), Started::Waiting);
    id
}

async fn waiting(app: &App) -> Vec<Waiting> {
    app.engine.waiting(app.chat.id).await.unwrap()
}

/// The texts that wait, with a mark on the held ones.
async fn queue(app: &App) -> Vec<String> {
    let show = |w: Waiting| format!("{}{}", w.text, if w.held { " (held)" } else { "" });
    waiting(app).await.into_iter().map(show).collect()
}

/// Until nothing runs or waits to run.
async fn quiet(app: &App) -> Vec<StoredMessage> {
    let done = async {
        loop {
            let messages = app.messages().await;
            let running = messages.iter().any(|m| m.turn_status == Status::Running);
            if !running && !app.engine.is_running(app.chat.id) {
                return messages;
            }
            pause().await;
        }
    };
    timeout(Duration::from_secs(60), done)
        .await
        .expect("no end")
}

fn questions(messages: &[StoredMessage]) -> Vec<String> {
    let user = messages.iter().filter(|message| message.call.is_none());
    user.map(shown).collect()
}

fn refused<T>(result: Result<T, SendError>) -> String {
    result.err().expect("not refused").to_string()
}

#[tokio::test]
async fn messages_are_sent_in_order() {
    let app = App::new([stuck("One")]).await;
    let first = app.send("a").await;
    for text in ["b", "c", "d"] {
        wait(&app, text).await;
    }
    assert_eq!(queue(&app).await, ["b", "c", "d"]);
    assert_eq!(app.messages().await.len(), 2);
    // Stopping sends the first one that waits, without anything else.
    app.engine.stop(first);
    let messages = quiet(&app).await;
    assert_eq!(questions(&messages), ["a", "b", "c", "d"]);
    assert_eq!(shown(&messages[1]), "One");
    assert_eq!(messages[1].turn_status, Status::Stopped);
    assert!(
        messages[2..]
            .iter()
            .all(|m| m.turn_status == Status::Completed)
    );
    assert!(queue(&app).await.is_empty());
    assert_eq!(app.calls(), 4);
}

#[tokio::test]
async fn only_ten_can_wait() {
    let app = App::new([stuck("One")]).await;
    app.send("a").await;
    for number in 0..10 {
        wait(&app, &number.to_string()).await;
    }
    let refusal = refused(app.try_send("x").await);
    assert_eq!(refusal, ConversationError::QueueFull.to_string());
    // The same one again already waits.
    let id = waiting(&app).await[3].id;
    let again = NewMessage::new(id, app.chat.id, "3".into());
    assert_eq!(app.engine.send(again).await.unwrap(), Started::Waiting);
    let other = NewMessage::new(id, new_chat(&app.store).await.id, "3".into());
    let refusal = refused(app.engine.send(other).await);
    assert_eq!(refusal, ConversationError::Changed.to_string());
    assert_eq!(waiting(&app).await.len(), 10);
}

#[tokio::test]
async fn send_now_goes_first_and_keeps_the_reply() {
    let app = App::new([stuck("One")]).await;
    app.send("a").await;
    wait(&app, "b").await;
    let urgent = wait(&app, "c").await;
    app.wait_for_text("One").await;
    app.engine.send_now(urgent).await.unwrap();
    let messages = quiet(&app).await;
    assert_eq!(questions(&messages), ["a", "c", "b"]);
    assert_eq!(shown(&messages[1]), "One");
    assert_eq!(messages[2].id, urgent);
    let refusal = refused(app.engine.send_now(urgent).await);
    assert_eq!(refusal, ConversationError::AlreadySent.to_string());
    let refusal = refused(app.engine.send_now(Id::new()).await);
    assert_eq!(refusal, ConversationError::NotFound.to_string());
}

#[tokio::test]
async fn stopping_as_the_reply_ends_sends_it_once() {
    let app = App::new([]).await;
    for run in 0..200 {
        let chat = new_chat(&app.store).await;
        let send = |text: &str| {
            let message = NewMessage::new(Id::new(), chat.id, text.into());
            app.engine.send(message)
        };
        app.model.next(reply("One two", Duration::from_micros(200)));
        app.model.next(reply("Three", QUICK));
        let turn = turn_of(send("a").await);
        let waits = send("b").await.unwrap() == Started::Waiting;
        sleep(Duration::from_micros(run * 25)).await;
        app.engine.stop(turn);
        while app.engine.is_running(chat.id)
            || !app.store.waiting(chat.id).await.unwrap().is_empty()
        {
            pause().await;
        }
        let messages = ended(&app.store, &chat).await;
        assert_eq!(questions(&messages), ["a", "b"], "{run} {waits}");
        assert_eq!(messages.last().unwrap().turn_status, Status::Completed);
    }
}

#[tokio::test]
async fn a_waiting_message_can_be_edited_and_removed() {
    let app = App::new([stuck("One")]).await;
    let turn = app.send("a").await;
    let (first, second) = (wait(&app, "b").await, wait(&app, "c").await);
    let edit = |id, version, text| app.engine.edit_waiting(id, version, text);
    edit(first, 1, "B").await.unwrap();
    // As after an answer that was lost.
    edit(first, 1, "B").await.unwrap();
    let conflict = ConversationError::VersionConflict.to_string();
    assert_eq!(refused(edit(first, 1, "bb").await), conflict);
    assert!(matches!(
        edit(first, 2, " \n").await,
        Err(SendError::Invalid)
    ));
    app.engine.remove_waiting(second).await.unwrap();
    app.engine.remove_waiting(second).await.unwrap();
    assert_eq!(waiting(&app).await[0].version, 2);
    app.engine.stop(turn);
    assert_eq!(questions(&quiet(&app).await), ["a", "B"]);
    // Too late: the original was sent.
    let sent = ConversationError::AlreadySent.to_string();
    assert_eq!(refused(edit(first, 2, "late").await), sent);
    assert_eq!(refused(app.engine.remove_waiting(first).await), sent);
}

#[tokio::test]
async fn an_edit_and_a_send_at_once_never_mix() {
    let app = App::new([]).await;
    for run in 0..200 {
        let chat = new_chat(&app.store).await;
        let id = Id::new();
        app.model.next(stuck("One"));
        let calls = app.calls();
        let first = NewMessage::new(Id::new(), chat.id, "a".into());
        let turn = turn_of(app.engine.send(first).await);
        let second = NewMessage::new(id, chat.id, "old".into());
        assert_eq!(app.engine.send(second).await.unwrap(), Started::Waiting);
        while app.calls() == calls {
            pause().await;
        }
        app.model.next(reply("Two", QUICK));
        app.engine.stop(turn);
        sleep(Duration::from_micros(run * 20)).await;
        let edited = app.engine.edit_waiting(id, 1, "new").await.is_ok();
        while app.engine.is_running(chat.id) {
            pause().await;
        }
        let messages = ended(&app.store, &chat).await;
        let expected = if edited { "new" } else { "old" };
        assert_eq!(questions(&messages), ["a", expected], "{run}");
    }
}

#[tokio::test]
async fn a_failure_holds_the_rest() {
    let broken = vec![
        Step::Wait(QUICK * 300),
        Step::Fail(failure(ErrorKind::Auth)),
    ];
    let app = App::new([broken]).await;
    app.send("a").await;
    wait(&app, "b").await;
    let last = wait(&app, "c").await;
    quiet(&app).await;
    assert_eq!(queue(&app).await, ["b (held)", "c (held)"]);
    assert_eq!(app.calls(), 1);

    // A new message does not send the ones that are held, but the ones that come after it do.
    app.send("d").await;
    wait(&app, "e").await;
    assert_eq!(questions(&quiet(&app).await), ["a", "d", "e"]);
    assert_eq!(queue(&app).await, ["b (held)", "c (held)"]);

    app.engine.send_now(last).await.unwrap();
    assert_eq!(questions(&quiet(&app).await), ["a", "d", "e", "c", "b"]);
}

#[tokio::test]
async fn a_limit_holds_the_rest() {
    let app = App::new([]).await;
    app.send("a").await;
    wait(&app, "b").await;
    wait(&app, "c").await;
    app.limit(None, Some(1)).await;
    assert_eq!(questions(&quiet(&app).await), ["a", "b"]);
    assert_eq!(queue(&app).await, ["c (held)"]);
}

#[tokio::test]
async fn one_that_does_not_fit_spends_nothing() {
    let app = App::new([stuck("One")]).await;
    let turn = app.send("a").await;
    wait(&app, &"x".repeat(5_000)).await;
    wait(&app, "c").await;
    let small = "UPDATE models SET context_window = 21000";
    let work = app.store.write(move |c| Ok(c.execute(small, [])?));
    work.await.unwrap();
    app.engine.stop(turn);
    let messages = quiet(&app).await;
    assert_eq!(questions(&messages), ["a"]);
    assert_eq!(messages.last().unwrap().turn_status, Status::Stopped);
    // It stays where the user can change it.
    let held: Vec<_> = waiting(&app).await.iter().map(|one| one.held).collect();
    assert_eq!((app.calls(), held), (1, vec![true, true]));
}

/// Opens a copy of the data, as if the app had been killed now.
async fn killed(app: &App) -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy.db");
    app.store.snapshot(&copy).await.unwrap();
    let store = Store::open(&copy).unwrap();
    store.recover().await.unwrap();
    (dir, store)
}

#[tokio::test]
async fn a_restart_holds_them_all() {
    let app = App::new([stuck("One"), stuck("Two")]).await;
    let turn = app.send("a").await;
    wait(&app, "b").await;
    let urgent = wait(&app, "c").await;
    for (step, sent) in [(0, 1), (1, 2), (2, 2)] {
        match step {
            1 => {
                app.engine.send_now(urgent).await.unwrap();
                app.wait_for(3, "Two").await;
            }
            2 => app.engine.shut_down().await,
            _ => {}
        }
        let (_dir, store) = killed(&app).await;
        let messages = messages(&store, &app.chat).await;
        let waiting = store.waiting(app.chat.id).await.unwrap();
        assert_eq!(questions(&messages).len(), sent);
        assert_eq!(waiting.len(), 3 - sent);
        assert!(waiting.iter().all(|message| message.held));
        assert_eq!(messages.last().unwrap().turn_status, Status::Interrupted);
        store.close().await;
    }
    app.engine.stop(turn);
}

#[tokio::test]
async fn a_waiting_message_keeps_its_quote_and_its_model() {
    let app = App::new([reply("One", QUICK), stuck("Two")]).await;
    app.send("a").await;
    let seen = app.ended().await;
    let turn = app.send("b").await;
    // Or the next one would take its script.
    app.wait_for_live("Two").await;
    let models = app.store.models().await.unwrap();
    let source = QuoteRange {
        message_id: seen[1].id,
        start: 1,
        end: 3,
    };
    let message = |quotes, model_id| NewMessage {
        quotes,
        model_id: Some(model_id),
        ..NewMessage::new(Id::new(), app.chat.id, "c".into())
    };
    let sent = app.engine.send(message(vec![source], models[1].id)).await;
    assert_eq!(sent.unwrap(), Started::Waiting);
    let wrong = QuoteRange { end: 9, ..source };
    let refusal = refused(app.engine.send(message(vec![wrong], models[1].id)).await);
    assert_eq!(refusal, ConversationError::BadQuote.to_string());
    let refusal = refused(app.engine.send(message(Vec::new(), Id::new())).await);
    assert_eq!(refusal, ConversationError::UnknownModel.to_string());

    let waiting = &waiting(&app).await[0];
    let quote = PartBody::Quote {
        text: "ne".into(),
        source,
    };
    assert_eq!(waiting.quotes[0].body(), &quote);
    assert_eq!(waiting.model_id, Some(models[1].id));
    // The reply that is being written does not change its model.
    let chat = app.store.instance(app.chat.id).await.unwrap().unwrap();
    assert_eq!(chat.model_id, models[0].id);
    app.engine.stop(turn);
    quiet(&app).await;
    let received = app.model.received();
    let last = received.last().unwrap();
    assert_eq!(last.model, models[1].name);
    let question = "The user quotes your earlier message:\n> ne\n\nc";
    assert!(last.history.last() == Some(&Sent::User(question.into())));
}

#[tokio::test]
async fn deleting_the_conversation_empties_its_queue() {
    let app = App::new([stuck("One")]).await;
    app.send("a").await;
    wait(&app, "b").await;
    let id = app.chat.id.to_string();
    let delete = app.store.write(move |connection| {
        connection.execute("DELETE FROM instances WHERE id = ?1", [id])?;
        let sql = "SELECT count(*) FROM queued_messages";
        Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?)
    });
    assert_eq!(delete.await.unwrap(), 0);
}

#[tokio::test]
async fn the_window_knows_of_each_change() {
    let app = App::new([stuck("One")]).await;
    let turn = app.send("a").await;
    let mut window = app.engine.updates().subscribe();
    let mut news = async || {
        let wait = async {
            while window.next().await
                != (Update::QueueChanged {
                    instance_id: app.chat.id,
                })
            {}
        };
        timeout(Duration::from_secs(5), wait)
            .await
            .expect("no news");
    };
    let id = wait(&app, "b").await;
    news().await;
    app.engine.edit_waiting(id, 1, "c").await.unwrap();
    news().await;
    app.engine.stop(turn);
    news().await;
    quiet(&app).await;
}

#[tokio::test]
async fn an_edit_that_does_not_fit_is_refused() {
    let app = App::new([stuck("One")]).await;
    app.window(21_000).await;
    app.send("a").await;
    let id = wait(&app, "b").await;
    let long = "x".repeat(5_000);
    let refusal = refused(app.engine.edit_waiting(id, 1, &long).await);
    assert_eq!(refusal, SendError::ContextTooLarge.to_string());
    assert_eq!(queue(&app).await, ["b"]);
}

#[tokio::test]
async fn what_no_longer_fits_stays_in_the_queue() {
    // A stopped reply has no count, so its text counts in full.
    let shown = "x".repeat(2_500);
    let app = App::new([stuck(&shown)]).await;
    app.window(21_000).await;
    let first = app.send("a").await;
    let long = "x".repeat(1_500);
    let id = wait(&app, &long).await;
    app.wait_for_text(&shown).await;
    app.engine.stop(first);
    let messages = quiet(&app).await;
    assert_eq!(questions(&messages), ["a"]);
    assert_eq!(queue(&app).await, [format!("{long} (held)")]);
    let refusal = refused(app.engine.send_now(id).await);
    assert_eq!(refusal, SendError::ContextTooLarge.to_string());
    // The conversation still works.
    app.send("c").await;
    assert_eq!(questions(&quiet(&app).await), ["a", "c"]);
}
