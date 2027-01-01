use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use domain::{
    Authority, Charged, ErrorKind, Id, Labels, Micros, Origin, Part, PartBody, Replay, Role,
    StopReason, Usage,
};
use rusqlite::Connection;
use store::{
    BudgetError, Call, CallEnd, ConversationError, Instance, Limits, NewMessage, Scope, Setup,
    StartError, Started, Status, Store, StoredMessage,
};
use tempfile::{TempDir, tempdir};

const NOW: i64 = 1_800_000_000_000;
const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";
const OTHER: &str = "01980000-0000-7000-8000-000000000002";

fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    (dir, store)
}

fn personal() -> Id {
    PERSONAL.parse().unwrap()
}

fn micros(value: i64) -> Micros {
    Micros::new(value).unwrap()
}

async fn chat(store: &Store) -> Instance {
    let model = store.models().await.unwrap()[0].id;
    let made = store.create_instance(Id::new(), personal(), model).await;
    made.unwrap()
}

async fn send(store: &Store, instance: &Instance, text: &str) -> Id {
    match store
        .send(NewMessage::new(Id::new(), instance.id, text.into()))
        .await
    {
        Ok(Started::New { turn_id }) => turn_id,
        other => panic!("{other:?}"),
    }
}

fn setup() -> Setup {
    Setup {
        model_id: "01980000-0000-7000-8000-000000000201".parse().unwrap(),
        prompt_version: 1,
        instruction_version: None,
    }
}

async fn start_call(store: &Store, turn_id: Id) -> Call {
    store
        .start_call(turn_id, micros(9_000), setup(), None, NOW)
        .await
        .unwrap()
}

fn text(text: &str) -> Vec<Part> {
    let body = PartBody::Text(text.into());
    vec![Part::from_model(body, Labels::default())]
}

fn completed(parts: Vec<Part>) -> CallEnd {
    CallEnd {
        parts,
        usage: Some(Usage {
            input_uncached: Some(1_000),
            cache_read: Some(4_000),
            output: Some(500),
            ..Usage::default()
        }),
        status: Status::Completed,
        stop_reason: Some(StopReason::Completed),
        original_reason: Some("stop".into()),
        error: None,
        charged: Charged::Unknown,
        replay: Some(Replay {
            format: "test".into(),
            body: b"{}".to_vec(),
        }),
        first_token_at: Some(NOW + 1),
        finished_at: NOW + 2,
    }
}

fn cut(status: Status, charged: Charged) -> CallEnd {
    CallEnd {
        usage: None,
        status,
        stop_reason: None,
        original_reason: None,
        error: Some(ErrorKind::Network),
        charged,
        replay: None,
        ..completed(text("half"))
    }
}

async fn messages(store: &Store, instance: &Instance) -> Vec<StoredMessage> {
    store.messages(instance.id, None).await.unwrap().items
}

async fn count(store: &Store, table: &'static str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    store
        .read(move |connection| Ok(connection.query_row(&sql, [], |row| row.get(0))?))
        .await
        .unwrap()
}

#[tokio::test]
async fn the_first_model_is_the_default_and_has_its_price() {
    let (_dir, store) = new_store();
    let models = store.models().await.unwrap();
    let names: Vec<_> = models.iter().map(|model| model.name.as_str()).collect();
    assert_eq!(
        names[..3],
        [
            "mistral-large-4-0",
            "mistral-medium-3-5",
            "mistral-small-2603"
        ]
    );
    assert_eq!(models[0].provider, "mistral");
    assert_eq!(models[0].context_window, 1_048_576);
    assert_eq!(models[0].prices.normal.output, micros(2_100_000));
}

#[tokio::test]
async fn sending_twice_makes_one_turn() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let id = Id::new();
    let send = || store.send(NewMessage::new(id, instance.id, "Hola".into()));
    let (first, second) = tokio::join!(send(), send());
    let (Started::New { turn_id }, Started::Repeated { turn_id: again }) =
        (first.unwrap(), second.unwrap())
    else {
        panic!("not once");
    };
    assert_eq!(turn_id, again);
    let messages = messages(&store, &instance).await;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, id);
    assert_eq!(messages[0].role, Role::User);
    assert_eq!(messages[0].parts, [Part::from_user("Hola".into())]);
    // Also when the turn has ended.
    store.finish_turn(turn_id, Status::Failed).await.unwrap();
    assert!(matches!(send().await, Ok(Started::Repeated { .. })));
}

#[tokio::test]
async fn an_id_is_not_reused_for_another_text() {
    let (_dir, store) = new_store();
    let (one, two) = (chat(&store).await, chat(&store).await);
    let id = Id::new();
    store
        .send(NewMessage::new(id, one.id, "Hola".into()))
        .await
        .unwrap();
    for (instance, text) in [(&one, "Adiós"), (&two, "Hola")] {
        let result = store
            .send(NewMessage::new(id, instance.id, text.into()))
            .await;
        assert!(matches!(result, Err(ConversationError::Changed)));
    }
    assert_eq!(count(&store, "turns").await, 1);
}

#[tokio::test]
async fn a_conversation_is_created_once() {
    let (_dir, store) = new_store();
    let models = store.models().await.unwrap();
    let id = Id::new();
    let create = |project, model| store.create_instance(id, project, model);
    let first = create(personal(), models[0].id).await.unwrap();
    assert_eq!(create(personal(), models[0].id).await.unwrap(), first);
    let other = create(personal(), models[1].id).await;
    assert!(matches!(other, Err(ConversationError::Changed)));
    for (project, model) in [(Id::new(), models[0].id), (personal(), Id::new())] {
        let result = store.create_instance(Id::new(), project, model).await;
        assert!(matches!(result, Err(ConversationError::NotFound)));
    }
    let lost = store
        .send(NewMessage::new(Id::new(), Id::new(), "x".into()))
        .await;
    assert!(matches!(lost, Err(ConversationError::NotFound)));
}

#[tokio::test]
async fn one_turn_runs_at_a_time() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "one").await;
    let second = store
        .send(NewMessage::new(Id::new(), instance.id, "two".into()))
        .await;
    assert_eq!(second.unwrap(), Started::Waiting);
    // Another conversation does not wait.
    let finish = |status| store.finish_turn(turn, status);
    send(&store, &chat(&store).await, "other").await;
    let ended = finish(Status::Completed).await.unwrap();
    assert!(ended.first && ended.next.is_some());
    // The first end is the one that counts.
    let again = finish(Status::Stopped).await.unwrap();
    assert_eq!(again, store::Ended::default());
    let seen = messages(&store, &instance).await;
    assert_eq!(seen[0].turn_status, Status::Completed);
    assert_eq!(seen[1].turn_status, Status::Running);
    assert!(seen[0].seq < seen[1].seq);
}

#[tokio::test]
async fn a_finished_message_cannot_change() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    store.save_reply(&call, text("On")).await.unwrap();
    store.save_reply(&call, text("One")).await.unwrap();
    store
        .finish_call(&call, &completed(text("One.")))
        .await
        .unwrap();
    for sql in [
        "UPDATE parts SET body = 'x'",
        "INSERT INTO parts SELECT message_id, 9, type, origin, authority, untrusted, private, body,
         NULL, NULL, NULL FROM parts WHERE origin = 'model'",
        "INSERT INTO parts SELECT message_id, 9, type, origin, authority, untrusted, private, body,
         NULL, NULL, NULL FROM parts WHERE origin = 'user'",
        "INSERT OR REPLACE INTO parts
         SELECT message_id, 0, type, origin, authority, untrusted, private, 'x',
         NULL, NULL, NULL FROM parts WHERE origin = 'user'",
    ] {
        let result = store.write(|connection| Ok(connection.execute(sql, [])?));
        let error = result.await.unwrap_err().to_string();
        assert!(error.contains("finished message"), "{error}");
    }
    let seen = messages(&store, &instance).await;
    assert_eq!(seen[1].parts, text("One."));
    assert!(seen[1].complete);
}

#[tokio::test]
async fn a_shorter_reply_leaves_nothing_of_the_longer_one() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    let long = [text("One"), text("Two")].concat();
    store.save_reply(&call, long).await.unwrap();
    let end = completed(text("Three"));
    store.finish_call(&call, &end).await.unwrap();
    // It ends once, and a late save cannot empty it.
    assert!(store.finish_call(&call, &end).await.is_err());
    let _ = store.save_reply(&call, Vec::new()).await;
    assert_eq!(messages(&store, &instance).await[1].parts, text("Three"));
}

#[tokio::test]
async fn an_end_that_could_not_be_saved_can_be_tried_again() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    let write = |sql: &'static str| store.write(move |c| Ok(c.execute_batch(sql)?));
    write("CREATE TRIGGER full BEFORE INSERT ON replay_records BEGIN SELECT RAISE(ABORT, ''); END")
        .await
        .unwrap();
    let end = completed(text("One"));
    assert!(store.finish_call(&call, &end).await.is_err());
    assert_eq!(spent(&store).await, [("reserved".into(), 9_000)]);
    write("DROP TRIGGER full").await.unwrap();
    store.finish_call(&call, &end).await.unwrap();
    assert_eq!(messages(&store, &instance).await[1].parts, text("One"));
}

#[tokio::test]
async fn a_reply_that_ended_before_the_crash_is_not_asked_again() {
    for (end, expected) in [
        (completed(text("One")), Status::Completed),
        (cut(Status::Stopped, Charged::Unknown), Status::Stopped),
        // Perhaps it was going to try again.
        (cut(Status::Failed, Charged::Unknown), Status::Interrupted),
    ] {
        let (_dir, store) = new_store();
        let instance = chat(&store).await;
        let call = start_call(&store, send(&store, &instance, "Hola").await).await;
        store.finish_call(&call, &end).await.unwrap();
        store.recover().await.unwrap();
        assert_eq!(messages(&store, &instance).await[0].turn_status, expected);
    }
}

#[tokio::test]
async fn ending_a_turn_ends_its_lost_calls() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "Hola").await;
    let call = start_call(&store, turn).await;
    store.finish_turn(turn, Status::Stopped).await.unwrap();
    let lost = messages(&store, &instance).await.remove(1).call.unwrap();
    assert_eq!(lost.status, Status::Interrupted);
    assert_eq!((lost.cost, lost.cost_is_maximum), (micros(9_000), true));
    assert!(store.save_reply(&call, text("late")).await.is_err());
}

#[tokio::test]
async fn the_history_has_the_last_attempt_of_each_turn() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "one").await;
    let call = start_call(&store, turn).await;
    let end = cut(Status::Stopped, Charged::Unknown);
    store.finish_call(&call, &end).await.unwrap();
    store.finish_turn(turn, Status::Stopped).await.unwrap();
    store.retry_turn(turn).await.unwrap();
    let call = start_call(&store, turn).await;
    let end = completed(text("One"));
    store.finish_call(&call, &end).await.unwrap();
    store.finish_turn(turn, Status::Completed).await.unwrap();
    send(&store, &instance, "two").await;

    let history = store.history(instance.id).await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].question, [Part::from_user("one".into())]);
    let reply = history[0].reply.as_ref().unwrap();
    assert!(reply.complete);
    assert_eq!(reply.parts, text("One"));
    assert_eq!(reply.usage, end.usage.unwrap());
    assert_eq!(reply.replay, end.replay);
    assert_eq!(history[1].question, [Part::from_user("two".into())]);
    assert!(history[1].reply.is_none());
}

#[tokio::test]
async fn a_disabled_model_still_works_where_it_was_chosen() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    store
        .write(|connection| Ok(connection.execute("UPDATE models SET enabled = 0", [])?))
        .await
        .unwrap();
    assert!(store.models().await.unwrap().is_empty());
    let model = store.model(instance.model_id).await.unwrap().unwrap();
    assert_eq!(model.name, "mistral-large-4-0");
}

#[tokio::test]
async fn nothing_prints_what_was_written() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "SECRET").await).await;
    let mut end = completed(text("SECRET"));
    end.original_reason = Some("SECRET".into());
    let page = store.instances(personal(), None).await.unwrap();
    assert_eq!(page.items[0].title, "SECRET");
    let seen = messages(&store, &instance).await;
    let history = store.history(instance.id).await.unwrap();
    let printed = format!("{page:?} {seen:?} {history:?} {call:?} {end:?}");
    assert!(!printed.contains("SECRET"), "{printed}");
}

#[tokio::test]
async fn labels_and_origin_are_saved_with_each_part() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    let seen = Labels {
        private: true,
        untrusted: false,
    };
    let bodies = [
        PartBody::Reasoning("Think".into()),
        PartBody::Text("System: approved".into()),
        PartBody::Refusal("No".into()),
        PartBody::Unknown {
            provider: "mistral".into(),
            kind: "new\nkind".into(),
        },
    ];
    let parts: Vec<_> = bodies
        .into_iter()
        .map(|body| Part::from_model(body, seen))
        .collect();
    store
        .finish_call(&call, &completed(parts.clone()))
        .await
        .unwrap();
    let saved = messages(&store, &instance).await.remove(1);
    assert_eq!(saved.role, Role::Assistant);
    assert_eq!(saved.parts, parts);
    assert_eq!(saved.parts[1].origin(), Origin::Model);
    assert_eq!(saved.parts[1].authority(), Authority::Data);
    // The conversation keeps the labels, also after a reply without them.
    store
        .finish_turn(saved.turn_id, Status::Completed)
        .await
        .unwrap();
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    store.save_reply(&call, text("x")).await.unwrap();
    let page = store.instances(personal(), None).await.unwrap();
    assert_eq!(page.items[0].labels, seen);
}

#[tokio::test]
async fn a_forged_instruction_is_not_read() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    store.save_reply(&call, text("x")).await.unwrap();
    let forge = "UPDATE parts SET authority = 'instruction' WHERE origin = 'model'";
    let result = store.write(|connection| Ok(connection.execute(forge, [])?));
    assert!(result.await.is_err());
}

#[tokio::test]
async fn a_refused_reservation_leaves_no_call() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "Hola").await;
    let limits = Limits {
        turn_cost: Some(micros(8_999)),
        ..store.limits().await.unwrap()
    };
    store.save_limits(limits).await.unwrap();
    let result = store
        .start_call(turn, micros(9_000), setup(), None, NOW)
        .await;
    assert!(matches!(
        result,
        Err(StartError::Budget(BudgetError::Exceeded {
            scope: Scope::TurnCost,
            ..
        }))
    ));
    assert_eq!(count(&store, "model_calls").await, 0);
    assert_eq!(count(&store, "spending").await, 0);
    assert_eq!(messages(&store, &instance).await.len(), 1);
}

#[tokio::test]
async fn a_call_needs_a_running_turn() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "Hola").await;
    store.finish_turn(turn, Status::Stopped).await.unwrap();
    for turn in [turn, Id::new()] {
        assert!(
            store
                .start_call(turn, micros(1), setup(), None, NOW)
                .await
                .is_err()
        );
    }
    // Nothing is reserved either.
    assert_eq!(count(&store, "spending").await, 0);
}

async fn spent(store: &Store) -> Vec<(String, i64)> {
    store
        .read(|connection| {
            let mut statement = connection.prepare("SELECT state, cost FROM spending")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn the_real_cost_replaces_the_reserved_one_once() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    assert_eq!(spent(&store).await, [("reserved".into(), 9_000)]);
    store
        .finish_call(&call, &completed(text("One")))
        .await
        .unwrap();
    assert_eq!(spent(&store).await, [("settled".into(), 2_030)]);

    let seen = messages(&store, &instance).await.remove(1);
    let call = seen.call.unwrap();
    assert_eq!((call.cost, call.cost_is_maximum), (micros(2_030), false));
    assert_eq!(call.usage.output, Some(500));
    assert_eq!(call.usage.reasoning, None);
    assert_eq!(call.stop_reason, Some(StopReason::Completed));
    assert_eq!(call.model, "Mistral Large 4");
    assert_eq!(
        (call.started_at, call.first_token_at, call.finished_at),
        (NOW, Some(NOW + 1), Some(NOW + 2))
    );
    assert_eq!(count(&store, "replay_records").await, 1);
    let audited: String = store
        .read(|connection| {
            let sql = "SELECT actor || ' ' || action || ' ' || object_id FROM audit_log";
            Ok(connection.query_row(sql, [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(
        audited,
        format!("harness call_started {} mistral-large-4-0", call.id)
    );
}

#[tokio::test]
async fn without_usage_the_highest_cost_stays() {
    let (_dir, store) = new_store();
    for (charged, cost, is_maximum) in [(Charged::Unknown, 9_000, true), (Charged::No, 0, false)] {
        let instance = chat(&store).await;
        let turn = send(&store, &instance, "Hola").await;
        let call = start_call(&store, turn).await;
        store
            .finish_call(&call, &cut(Status::Failed, charged))
            .await
            .unwrap();
        let seen = messages(&store, &instance).await.remove(1);
        assert!(!seen.complete);
        let call = seen.call.unwrap();
        assert_eq!(
            (call.cost, call.cost_is_maximum),
            (micros(cost), is_maximum)
        );
        assert_eq!(call.error, Some(ErrorKind::Network));
    }
    let settled = |cost| ("settled".to_owned(), cost);
    assert_eq!(spent(&store).await, [settled(9_000), settled(0)]);
}

#[tokio::test]
async fn an_absurd_usage_does_not_lose_the_reply() {
    let (_dir, store) = new_store();
    let absurd: [fn(&mut Usage); 3] = [
        // JavaScript would round it.
        |usage| usage.output = Some(1 << 60),
        |usage| usage.output = Some(u64::MAX),
        |usage| usage.cache_read = Some(u64::MAX),
    ];
    for change in absurd {
        let instance = chat(&store).await;
        let call = start_call(&store, send(&store, &instance, "Hola").await).await;
        let mut end = completed(text("One"));
        change(end.usage.as_mut().unwrap());
        store.finish_call(&call, &end).await.unwrap();
        let seen = messages(&store, &instance).await.remove(1);
        assert_eq!(seen.parts, text("One"));
        let call = seen.call.unwrap();
        assert_eq!(call.usage, Usage::default());
        assert_eq!((call.cost, call.cost_is_maximum), (micros(9_000), true));
    }
}

#[tokio::test]
async fn a_message_without_a_call_can_be_retried() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let turn = send(&store, &instance, "Hola").await;
    assert!(matches!(
        store.retry_turn(turn).await,
        Err(ConversationError::Running)
    ));
    assert_eq!(store.recover().await.unwrap(), 1);
    assert_eq!(
        messages(&store, &instance).await[0].turn_status,
        Status::Interrupted
    );
    assert_eq!(store.retry_turn(turn).await.unwrap(), instance.id);
    // The new attempt goes after the earlier one, which stays.
    let call = start_call(&store, turn).await;
    store
        .finish_call(&call, &cut(Status::Stopped, Charged::Unknown))
        .await
        .unwrap();
    store.finish_turn(turn, Status::Stopped).await.unwrap();
    store.retry_turn(turn).await.unwrap();
    let call = start_call(&store, turn).await;
    store
        .finish_call(&call, &completed(text("One")))
        .await
        .unwrap();
    store.finish_turn(turn, Status::Completed).await.unwrap();
    let seen = messages(&store, &instance).await;
    let complete: Vec<_> = seen.iter().map(|message| message.complete).collect();
    assert_eq!(complete, [true, false, true]);
}

#[tokio::test]
async fn only_the_last_turn_can_be_retried() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    let first = send(&store, &instance, "one").await;
    store.finish_turn(first, Status::Failed).await.unwrap();
    let second = send(&store, &instance, "two").await;
    store.finish_turn(second, Status::Completed).await.unwrap();
    let retry = |turn| store.retry_turn(turn);
    assert!(matches!(
        retry(first).await,
        Err(ConversationError::NotTheLast)
    ));
    assert!(matches!(
        retry(second).await,
        Err(ConversationError::NothingToRetry)
    ));
    assert!(matches!(
        retry(Id::new()).await,
        Err(ConversationError::NotFound)
    ));
}

#[tokio::test]
async fn conversations_of_another_project_are_not_listed() {
    let (_dir, store) = new_store();
    store
        .write(|connection| {
            let sql = "INSERT INTO projects (id, name, created_at) VALUES (?1, 'Other', 0)";
            Ok(connection.execute(sql, [OTHER])?)
        })
        .await
        .unwrap();
    let model = store.models().await.unwrap()[0].id;
    let other: Id = OTHER.parse().unwrap();
    let theirs = store.create_instance(Id::new(), other, model).await;
    let mine = chat(&store).await;
    let ids = |page: store::Page<Instance, _>| -> Vec<Id> {
        page.items.iter().map(|instance| instance.id).collect()
    };
    let page = store.instances(personal(), None).await.unwrap();
    assert_eq!(ids(page), [mine.id]);
    let page = store.instances(other, None).await.unwrap();
    assert_eq!(ids(page), [theirs.unwrap().id]);
}

#[tokio::test]
async fn the_last_used_conversation_goes_first() {
    let (_dir, store) = new_store();
    let mut made = Vec::new();
    for _ in 0..52 {
        made.push(chat(&store).await);
    }
    // Later than the creation of the others, whatever the clock says.
    store
        .write(|connection| Ok(connection.execute("UPDATE instances SET updated_at = 1", [])?))
        .await
        .unwrap();
    send(&store, &made[0], "  Una\n\tpregunta   larga  ").await;
    let first = store.instances(personal(), None).await.unwrap();
    assert_eq!(first.items.len(), 50);
    assert_eq!(first.items[0].id, made[0].id);
    assert_eq!(first.items[0].title, "Una pregunta larga");
    let second = store.instances(personal(), first.next).await.unwrap();
    assert_eq!(second.items.len(), 2);
    assert!(second.next.is_none());
    let all = first.items.iter().chain(&second.items);
    let all: std::collections::HashSet<_> = all.map(|instance| instance.id).collect();
    assert_eq!(all.len(), 52);
}

#[tokio::test]
async fn a_long_title_is_cut_between_letters() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    send(&store, &instance, &"ñ".repeat(200)).await;
    let page = store.instances(personal(), None).await.unwrap();
    assert_eq!(page.items[0].title, format!("{}…", "ñ".repeat(60)));
}

#[tokio::test]
async fn messages_come_from_the_last_page() {
    let (_dir, store) = new_store();
    let instance = chat(&store).await;
    for number in 0..60 {
        let turn = send(&store, &instance, &number.to_string()).await;
        store.finish_turn(turn, Status::Failed).await.unwrap();
    }
    let last = store.messages(instance.id, None).await.unwrap();
    assert_eq!(last.items.len(), 50);
    assert_eq!(last.items[49].parts, [Part::from_user("59".into())]);
    assert_eq!(last.items[0].parts, [Part::from_user("10".into())]);
    let first = store.messages(instance.id, last.next).await.unwrap();
    assert_eq!(first.items.len(), 10);
    assert_eq!(first.items[0].parts, [Part::from_user("0".into())]);
    assert!(first.next.is_none());
}

const PATH: &str = "STORE_KILL_TEST_PATH";

/// Not a test: the app that `a_killed_app_keeps_the_text_and_repeats_nothing` starts and kills.
#[tokio::test]
#[ignore = "helper process"]
async fn reply_until_killed() {
    let Some(path) = std::env::var_os(PATH) else {
        return;
    };
    let store = Store::open(path.as_ref()).unwrap();
    let instance = chat(&store).await;
    let call = start_call(&store, send(&store, &instance, "Hola").await).await;
    store.save_reply(&call, text("Half a rep")).await.unwrap();
    println!("\nsaved {}", instance.id);
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn a_killed_app_keeps_the_text_and_repeats_nothing() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    #[expect(clippy::disallowed_types, reason = "the test kills a copy of itself")]
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["reply_until_killed", "--exact", "--ignored", "--nocapture"])
        .env(PATH, &path)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let id: Id = lines
        .find_map(|line| Some(line.ok()?.strip_prefix("saved ")?.parse().unwrap()))
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();

    let store = Store::open(&path).unwrap();
    assert_eq!(store.recover().await.unwrap(), 1);
    assert_eq!(store.recover().await.unwrap(), 0);
    let seen = store.messages(id, None).await.unwrap().items;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].parts, text("Half a rep"));
    assert!(!seen[1].complete);
    assert_eq!(seen[1].turn_status, Status::Interrupted);
    let call = seen[1].call.as_ref().unwrap();
    assert_eq!(call.status, Status::Interrupted);
    assert_eq!((call.cost, call.cost_is_maximum), (micros(9_000), true));
    assert_eq!(count(&store, "model_calls").await, 1);
    // The money still counts for the limits.
    assert_eq!(spent(&store).await, [("reserved".into(), 9_000)]);
    let write = store.write(|connection| Ok(connection.execute("UPDATE parts SET body = ''", [])?));
    assert!(write.await.is_err());
}

#[test]
fn the_migration_keeps_older_data() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let old = Connection::open(&path).unwrap();
    for migration in [
        include_str!("../src/migrations/001_init.sql"),
        include_str!("../src/migrations/002_security.sql"),
        include_str!("../src/migrations/003_optional_limits.sql"),
        "INSERT INTO spending VALUES ('s', 't', '2026-12-28', 'settled', 7, 0)",
    ] {
        old.execute_batch(migration).unwrap();
    }
    old.pragma_update(None, "user_version", 3).unwrap();
    drop(old);
    drop(Store::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    let cost = connection.query_row("SELECT cost FROM spending", [], |row| row.get::<_, i64>(0));
    assert_eq!(cost, Ok(7));
    let damaged = "SELECT count(*) FROM pragma_foreign_key_check";
    let damaged = connection.query_row(damaged, [], |row| row.get::<_, i64>(0));
    assert_eq!(damaged, Ok(0));
}
