use std::time::Instant;

use domain::{Id, Micros, Usage};
use store::{DayCost, ModelStats, StatsFilter, Store, StoreError, Times};
use tempfile::{TempDir, tempdir};

const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";
const MISTRAL: &str = "01980000-0000-7000-8000-000000000201";
const CLAUDE: &str = "01980000-0000-7000-8000-000000000211";
const LUNA: &str = "01980000-0000-7000-8000-000000000223";

fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    (dir, store)
}

fn id(text: &str) -> Id {
    text.parse().unwrap()
}

fn micros(value: i64) -> Micros {
    Micros::new(value).unwrap()
}

fn days(from: &str, to: &str) -> StatsFilter {
    StatsFilter {
        project_id: None,
        from: from.into(),
        to: to.into(),
    }
}

/// A saved call, in the local time of the computer.
#[derive(Clone)]
struct Made {
    model: &'static str,
    at: &'static str,
    status: &'static str,
    cost: i64,
    is_maximum: bool,
    /// Milliseconds until the first token, and from it to the end.
    times: Option<(i64, i64)>,
}

const MADE: Made = Made {
    model: MISTRAL,
    at: "2026-12-10 12:00",
    status: "completed",
    cost: 10,
    is_maximum: false,
    times: None,
};

/// A conversation with these calls: 100 tokens read, 20 of the cache and 50 written in each one.
async fn chat(store: &Store, project: Id, calls: Vec<Made>) -> Id {
    let chat = store.create_instance(Id::new(), project, id(MISTRAL));
    let chat = chat.await.unwrap().id;
    let write = store.write(move |connection| {
        for (seq, call) in (1..).zip(&calls) {
            let (turn_id, call_id) = (Id::new().to_string(), Id::new().to_string());
            connection.execute(
                "INSERT INTO turns VALUES (?1, ?2, ?3, 'completed', 0, 0)",
                (&turn_id, chat.to_string(), seq),
            )?;
            let (wait, writing) = call.times.unzip();
            connection.execute(
                "INSERT INTO model_calls (id, turn_id, seq, model_id, price_id, spending_id,
                     prompt_version, status, cost, cost_is_maximum, input_uncached, cache_read,
                     output, started_at, first_token_at, finished_at)
                 SELECT ?1, ?2, 1, ?3, (SELECT id FROM model_prices WHERE model_id = ?3), '', 1,
                        ?4, ?5, ?6, 100, 20, 50, start, start + ?8, start + ?8 + ?9
                 FROM (SELECT unixepoch(?7, 'utc') * 1000 AS start)",
                (
                    &call_id,
                    &turn_id,
                    call.model,
                    call.status,
                    call.cost,
                    call.is_maximum,
                    call.at,
                    wait,
                    writing,
                ),
            )?;
        }
        Ok(())
    });
    write.await.unwrap();
    chat
}

fn row(model: &str, calls: u64, errors: u64, cost: i64) -> ModelStats {
    ModelStats {
        model_id: id(model),
        calls,
        errors,
        usage: Usage {
            input_uncached: Some(100 * calls),
            cache_read: Some(20 * calls),
            cache_write: Some(0),
            output: Some(50 * calls),
            reasoning: Some(0),
        },
        cost: micros(cost),
        has_maximum: false,
        first_token: None,
        speed: None,
    }
}

async fn delete(store: &Store, chat: Id) {
    store.mark_instance(chat).await.unwrap();
    while store.delete_next_marked().await.unwrap() {}
}

#[tokio::test]
async fn adds_calls_by_model() {
    let (_dir, store) = new_store();
    let (first, second) = ("2026-12-10 09:00", "2026-12-11 23:59");
    let calls = [
        (MISTRAL, first, "completed", 10),
        (MISTRAL, first, "failed", 1),
        (MISTRAL, second, "completed", 20),
        (CLAUDE, first, "stopped", 300),
        (CLAUDE, first, "completed", 400),
        (LUNA, second, "interrupted", 5),
    ];
    let calls = calls.map(|(model, at, status, cost)| Made {
        model,
        at,
        status,
        cost,
        ..MADE
    });
    chat(&store, id(PERSONAL), calls.into()).await;
    let filter = days("2026-12-10", "2026-12-11");
    let expected = [
        row(MISTRAL, 3, 1, 31),
        row(CLAUDE, 2, 0, 700),
        row(LUNA, 1, 0, 5),
    ];
    assert_eq!(store.stats(filter.clone()).await.unwrap(), expected);
    let cost = |day: &str, model, cost| DayCost {
        day: day.into(),
        model_id: id(model),
        cost: micros(cost),
    };
    let expected = [
        cost("2026-12-10", MISTRAL, 11),
        cost("2026-12-10", CLAUDE, 700),
        cost("2026-12-11", MISTRAL, 20),
        cost("2026-12-11", LUNA, 5),
    ];
    assert_eq!(store.daily_cost(filter).await.unwrap(), expected);
}

#[tokio::test]
async fn a_deleted_conversation_still_counts_once() {
    let (_dir, store) = new_store();
    let calls = vec![MADE, MADE];
    let deleted = chat(&store, id(PERSONAL), calls.clone()).await;
    chat(&store, id(PERSONAL), calls).await;
    let filter = days("2026-12-10", "2026-12-10");
    let stats = store.stats(filter.clone()).await.unwrap();
    let daily = store.daily_cost(filter.clone()).await.unwrap();
    assert_eq!(stats, [row(MISTRAL, 4, 0, 40)]);
    delete(&store, deleted).await;
    assert_eq!(store.stats(filter.clone()).await.unwrap(), stats);
    assert_eq!(store.daily_cost(filter).await.unwrap(), daily);
}

#[tokio::test]
async fn an_unknown_cost_is_marked() {
    let (_dir, store) = new_store();
    let unknown = Made {
        is_maximum: true,
        ..MADE
    };
    let other = Made {
        model: CLAUDE,
        ..MADE
    };
    let deleted = chat(&store, id(PERSONAL), vec![MADE, unknown, other]).await;
    let filter = days("2026-12-10", "2026-12-10");
    let marked = |stats: Vec<ModelStats>| stats.iter().map(|s| s.has_maximum).collect::<Vec<_>>();
    let stats = store.stats(filter.clone()).await.unwrap();
    assert_eq!(marked(stats), [true, false]);
    delete(&store, deleted).await;
    assert_eq!(marked(store.stats(filter).await.unwrap()), [true, false]);
}

#[tokio::test]
async fn the_first_day_and_the_last_are_included() {
    let (_dir, store) = new_store();
    let times = [
        "2026-12-09 23:59:59",
        "2026-12-10 00:00:00",
        "2026-12-11 23:59:59",
        "2026-12-12 00:00:00",
    ];
    let calls = times.map(|at| Made { at, ..MADE });
    let deleted = chat(&store, id(PERSONAL), calls.into()).await;
    for only_totals in [false, true] {
        if only_totals {
            delete(&store, deleted).await;
        }
        let stats = store.stats(days("2026-12-10", "2026-12-11")).await.unwrap();
        assert_eq!(stats, [row(MISTRAL, 2, 0, 20)]);
        let daily = store.daily_cost(days("2026-12-10", "2026-12-11")).await;
        let daily: Vec<_> = daily.unwrap().into_iter().map(|cost| cost.day).collect();
        assert_eq!(daily, ["2026-12-10", "2026-12-11"]);
    }
}

#[tokio::test]
async fn a_day_that_does_not_exist_is_refused() {
    let (_dir, store) = new_store();
    for (from, to) in [
        ("2026-12-10", "now"),
        ("2026-02-30", "2026-12-10"),
        ("", ""),
    ] {
        let refused = store.stats(days(from, to)).await;
        assert!(matches!(refused, Err(StoreError::Invalid)), "{from} {to}");
        let refused = store.daily_cost(days(from, to)).await;
        assert!(matches!(refused, Err(StoreError::Invalid)), "{from} {to}");
    }
}

#[tokio::test]
async fn a_project_only_sees_its_own() {
    let (_dir, store) = new_store();
    let other = store.create_project(Id::new(), "Other").await.unwrap().id;
    let deleted = chat(&store, id(PERSONAL), vec![MADE]).await;
    chat(&store, other, vec![MADE, MADE]).await;
    delete(&store, deleted).await;
    for (project_id, calls) in [(Some(id(PERSONAL)), 1), (Some(other), 2), (None, 3)] {
        let filter = StatsFilter {
            project_id,
            ..days("2026-12-10", "2026-12-10")
        };
        let cost = 10 * i64::try_from(calls).unwrap();
        let stats = store.stats(filter.clone()).await.unwrap();
        assert_eq!(stats, [row(MISTRAL, calls, 0, cost)]);
        let daily = store.daily_cost(filter).await.unwrap();
        assert_eq!(daily[0].cost, micros(cost));
    }
}

#[tokio::test]
async fn median_and_slow_with_few_calls() {
    type Case = (&'static [i64], Option<(u32, u32)>);
    let cases: [Case; 4] = [
        (&[], None),
        (&[700], Some((700, 700))),
        (&[900, 100], Some((100, 900))),
        (
            &[
                2000, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000, 1100, 1200, 1300, 1400,
                1500, 1600, 1700, 1800, 1900,
            ],
            Some((1000, 1900)),
        ),
    ];
    for (waits, expected) in cases {
        let (_dir, store) = new_store();
        let mut calls = vec![MADE];
        calls.extend(waits.iter().map(|wait| Made {
            times: Some((*wait, 500)),
            ..MADE
        }));
        chat(&store, id(PERSONAL), calls).await;
        let stats = store.stats(days("2026-12-10", "2026-12-10")).await.unwrap();
        let expected = expected.map(|(median, slow)| Times { median, slow });
        assert_eq!(stats[0].first_token, expected);
        // 50 tokens in half a second.
        assert_eq!(stats[0].speed, expected.map(|_| 100));
    }
}

#[tokio::test]
async fn the_speed_is_only_of_complete_replies() {
    let (_dir, store) = new_store();
    let made = |status, writing| Made {
        status,
        times: Some((100, writing)),
        ..MADE
    };
    let calls = vec![
        made("completed", 1_000),
        made("completed", 3_000),
        made("stopped", 1),
    ];
    chat(&store, id(PERSONAL), calls).await;
    let stats = store.stats(days("2026-12-10", "2026-12-10")).await.unwrap();
    assert_eq!(stats[0].speed, Some(25));

    // Everything at once has no speed.
    let (_dir, store) = new_store();
    chat(&store, id(PERSONAL), vec![made("completed", 0)]).await;
    let stats = store.stats(days("2026-12-10", "2026-12-10")).await.unwrap();
    assert_eq!(stats[0].speed, None);
}

#[tokio::test]
async fn hidden_reasoning_is_not_speed() {
    let (_dir, store) = new_store();
    let made = Made {
        times: Some((100, 1_000)),
        ..MADE
    };
    chat(&store, id(PERSONAL), vec![made]).await;
    let run = |sql: &'static str| store.write(move |connection| Ok(connection.execute(sql, [])?));
    run("UPDATE model_calls SET reasoning = 30").await.unwrap();
    let speed = async || {
        let stats = store.stats(days("2026-12-10", "2026-12-10")).await.unwrap();
        stats[0].speed
    };
    // The clock starts when it ends.
    assert_eq!(speed().await, Some(20));
    run(
        "INSERT INTO messages (id, instance_id, turn_id, model_call_id, seq, role, complete,
             schema_version, created_at)
         SELECT 'm', instance_id, turns.id, model_calls.id, 1, 'assistant', 0, 1, 0
         FROM model_calls JOIN turns ON turns.id = turn_id",
    )
    .await
    .unwrap();
    // A finished reply cannot change.
    run("UPDATE model_calls SET status = 'running'")
        .await
        .unwrap();
    run("INSERT INTO parts (message_id, position, type, origin, authority, untrusted, private, body)
         VALUES ('m', 0, 'reasoning', 'model', 'data', 0, 0, 'Mmm')")
        .await
        .unwrap();
    run("UPDATE model_calls SET status = 'completed'")
        .await
        .unwrap();
    assert_eq!(speed().await, Some(50));
}

#[tokio::test]
async fn the_same_total_as_the_spending_of_the_day() {
    let (_dir, store) = new_store();
    let chat = store.create_instance(Id::new(), id(PERSONAL), id(MISTRAL));
    let message = store::NewMessage::new(Id::new(), chat.await.unwrap().id, "Hola".into());
    let Ok(store::Started::New { turn_id }) = store.send(message).await else {
        panic!("not sent");
    };
    let setup = store::Setup {
        model_id: id(MISTRAL),
        prompt_version: 1,
        instruction_version: None,
    };
    let now = store::now();
    let call = store.start_call(turn_id, micros(900), setup, None, now);
    let _running = call.await.unwrap();
    let day = store.day_spending(now).await.unwrap();
    let stats = store.stats(days(&day.date, &day.date)).await.unwrap();
    assert_eq!((stats[0].cost, stats[0].has_maximum), (day.used, true));
}

/// By hand: `cargo test --release -p store --test stats -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "it measures"]
async fn a_year_is_fast() {
    let (_dir, store) = new_store();
    let chat = chat(&store, id(PERSONAL), vec![]).await.to_string();
    let write = store.write(move |connection| {
        let numbers = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n
                                               WHERE i < 100000)";
        connection.execute(
            &format!(
                "INSERT INTO turns {numbers} SELECT 't' || i, ?1, i, 'completed', 0, 0 FROM n"
            ),
            [chat],
        )?;
        let sql = format!(
            "INSERT INTO model_calls (id, turn_id, seq, model_id, price_id, spending_id,
                 prompt_version, status, cost, cost_is_maximum, input_uncached, output,
                 started_at, first_token_at, finished_at)
             {numbers} SELECT 'c' || i, 't' || i, 1, model_id, prices.id, '', 1, 'completed',
                 i, 0, 100, 50, start, start + i % 5000, start + 9000
             FROM (SELECT i, unixepoch('2026-01-01', 'utc') * 1000 + i * 315000 AS start,
                          i % 12 AS place FROM n)
             JOIN (SELECT model_id, id, row_number() OVER (ORDER BY model_id) - 1 AS place
                   FROM model_prices WHERE valid_from = 0) AS prices USING (place)"
        );
        Ok(connection.execute(&sql, [])?)
    });
    assert_eq!(write.await.unwrap(), 100_000);
    let year = days("2026-01-01", "2026-12-31");
    let start = Instant::now();
    let stats = store.stats(year.clone()).await.unwrap();
    println!("stats: {:?}", start.elapsed());
    assert_eq!(stats.len(), 12);
    let start = Instant::now();
    let daily = store.daily_cost(year).await.unwrap();
    println!("daily cost: {:?}, {} rows", start.elapsed(), daily.len());
}
