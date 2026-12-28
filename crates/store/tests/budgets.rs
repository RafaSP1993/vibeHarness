use domain::{Id, Micros};
use store::{BudgetError, Limits, Scope, Store};
use tempfile::{TempDir, tempdir};

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    (dir, store)
}

fn micros(value: i64) -> Micros {
    Micros::new(value).unwrap()
}

fn cents(value: i64) -> Micros {
    micros(value * 10_000)
}

/// A store with 1 USD for each turn and 5 USD for each day.
async fn with_limits() -> (TempDir, Store) {
    let (dir, store) = new_store();
    let limits = Limits {
        turn_cost: Some(cents(100)),
        turn_calls: 25,
        day_cost: Some(cents(500)),
    };
    store.save_limits(limits).await.unwrap();
    (dir, store)
}

/// Reserves in a new turn, so that only the limit of the day applies.
async fn reserve(store: &Store, cost: Micros, now: i64) -> Result<store::Reservation, BudgetError> {
    store.reserve(Id::new(), cost, now).await
}

fn refused_by<T>(result: Result<T, BudgetError>) -> (Scope, i64, i64) {
    match result {
        Err(BudgetError::Exceeded { scope, limit, used }) => (scope, limit, used),
        Err(error) => panic!("{error}"),
        Ok(_) => panic!("not refused"),
    }
}

#[tokio::test]
async fn it_starts_without_a_limit_of_money() {
    let (_dir, store) = new_store();
    let expected = Limits {
        turn_cost: None,
        turn_calls: 25,
        day_cost: None,
    };
    assert_eq!(store.limits().await.unwrap(), expected);
    let turn = Id::new();
    for _ in 0..2 {
        let _ = store.reserve(turn, Micros::MAX, NOW).await.unwrap();
    }
}

#[tokio::test]
async fn each_limit_works_without_the_other() {
    let (_dir, store) = new_store();
    let limits = |turn_cost, day_cost| Limits {
        turn_cost,
        turn_calls: 25,
        day_cost,
    };
    let only_turn = limits(Some(cents(1)), None);
    store.save_limits(only_turn).await.unwrap();
    assert_eq!(store.limits().await.unwrap(), only_turn);
    let result = reserve(&store, cents(2), NOW).await;
    assert_eq!(refused_by(result), (Scope::TurnCost, 10_000, 0));

    let only_day = limits(None, Some(Micros::ZERO));
    store.save_limits(only_day).await.unwrap();
    assert_eq!(store.limits().await.unwrap(), only_day);
    // Zero is a limit: nothing that costs money.
    let result = reserve(&store, micros(1), NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 0, 0));
    let _ = reserve(&store, Micros::ZERO, NOW).await.unwrap();
}

#[tokio::test]
async fn a_loop_is_stopped() {
    let (_dir, store) = new_store();
    let turn = Id::new();
    for _ in 0..25 {
        let reservation = store.reserve(turn, Micros::ZERO, NOW).await.unwrap();
        store.settle(reservation, Micros::ZERO).await.unwrap();
    }
    let result = store.reserve(turn, Micros::ZERO, NOW).await;
    assert_eq!(refused_by(result), (Scope::TurnCalls, 25, 25));
    // A new day does not give more calls to the same turn.
    let result = store.reserve(turn, Micros::ZERO, NOW + DAY).await;
    assert_eq!(refused_by(result), (Scope::TurnCalls, 25, 25));
    let _ = reserve(&store, Micros::ZERO, NOW).await.unwrap();
}

#[tokio::test]
async fn a_turn_cannot_pass_its_cost() {
    let (_dir, store) = with_limits().await;
    let turn = Id::new();
    let _ = store.reserve(turn, cents(60), NOW).await.unwrap();
    let result = store.reserve(turn, micros(400_001), NOW).await;
    assert_eq!(refused_by(result), (Scope::TurnCost, 1_000_000, 600_000));
    let _ = store.reserve(turn, cents(40), NOW).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_at_the_same_time_cannot_pass_the_limit() {
    let (_dir, store) = with_limits().await;
    let calls: Vec<_> = (0..50)
        .map(|_| {
            let store = store.clone();
            tokio::spawn(async move { reserve(&store, cents(100), NOW).await.is_ok() })
        })
        .collect();
    let mut successes = 0;
    for call in calls {
        successes += i32::from(call.await.unwrap());
    }
    assert_eq!(successes, 5);
}

#[tokio::test]
async fn a_smaller_real_cost_frees_the_rest() {
    let (_dir, store) = with_limits().await;
    let reservation = reserve(&store, cents(100), NOW).await.unwrap();
    store.settle(reservation, cents(10)).await.unwrap();
    for _ in 0..4 {
        let _ = reserve(&store, cents(100), NOW).await.unwrap();
    }
    let result = reserve(&store, micros(900_001), NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 5_000_000, 4_100_000));
    let _ = reserve(&store, cents(90), NOW).await.unwrap();
}

#[tokio::test]
async fn a_larger_real_cost_counts_in_full() {
    let (_dir, store) = with_limits().await;
    let reservation = reserve(&store, cents(1), NOW).await.unwrap();
    store.settle(reservation, cents(600)).await.unwrap();
    let result = reserve(&store, micros(1), NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 5_000_000, 6_000_000));
}

#[tokio::test]
async fn a_reservation_survives_a_crash() {
    let (dir, store) = with_limits().await;
    for _ in 0..5 {
        let _ = reserve(&store, cents(100), NOW).await.unwrap();
    }
    store.close().await;
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    let result = reserve(&store, micros(1), NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 5_000_000, 5_000_000));
}

#[tokio::test]
async fn the_day_is_the_local_one() {
    let (_dir, store) = with_limits().await;
    // The local midnight that follows `NOW`.
    let midnight: i64 = store
        .read(|connection| {
            let sql = "SELECT unixepoch(?1, 'unixepoch', 'localtime', 'start of day', '+1 day',
                                        'utc') * 1000";
            Ok(connection.query_row(sql, [NOW / 1000], |row| row.get(0))?)
        })
        .await
        .unwrap();
    for _ in 0..5 {
        let _ = reserve(&store, cents(100), NOW).await.unwrap();
    }
    let result = reserve(&store, cents(1), midnight - 1).await;
    assert_eq!(refused_by(result).0, Scope::DayCost);
    let _ = reserve(&store, cents(100), midnight).await.unwrap();
}

#[tokio::test]
async fn sums_cannot_overflow() {
    let (_dir, store) = with_limits().await;
    let first = reserve(&store, Micros::ZERO, NOW).await.unwrap();
    let second = reserve(&store, Micros::ZERO, NOW).await.unwrap();
    let result = reserve(&store, Micros::MAX, NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 5_000_000, 0));
    for reservation in [first, second] {
        store.settle(reservation, Micros::MAX).await.unwrap();
    }
    let result = reserve(&store, micros(1), NOW).await;
    assert_eq!(refused_by(result), (Scope::DayCost, 5_000_000, i64::MAX));
}

#[tokio::test]
async fn new_limits_apply_at_once_and_are_audited() {
    let (_dir, store) = new_store();
    let turn = Id::new();
    let limits = Limits {
        turn_cost: Some(cents(5)),
        turn_calls: 1,
        day_cost: Some(cents(4)),
    };
    store.save_limits(limits).await.unwrap();
    assert_eq!(store.limits().await.unwrap(), limits);

    let result = store.reserve(turn, cents(5), NOW).await;
    assert_eq!(refused_by(result).0, Scope::DayCost);
    let _ = store.reserve(turn, cents(4), NOW).await.unwrap();
    let result = store.reserve(turn, Micros::ZERO, NOW).await;
    assert_eq!(refused_by(result).0, Scope::TurnCalls);

    let audited: String = store
        .read(|connection| {
            let sql = "SELECT group_concat(actor || ' ' || action) FROM audit_log";
            Ok(connection.query_row(sql, [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(audited, "user limits_saved");
}

#[tokio::test]
async fn free_calls_work_without_money_left() {
    let (_dir, store) = with_limits().await;
    let turn = Id::new();
    let reservation = store.reserve(turn, cents(1), NOW).await.unwrap();
    store.settle(reservation, cents(600)).await.unwrap();
    let _ = store.reserve(turn, Micros::ZERO, NOW).await.unwrap();
}

#[tokio::test]
async fn saving_limits_repairs_missing_ones() {
    let (_dir, store) = new_store();
    let limits = store.limits().await.unwrap();
    store
        .write(|connection| Ok(connection.execute("DELETE FROM budgets", [])?))
        .await
        .unwrap();
    // Without limits, nothing is spent.
    let result = reserve(&store, Micros::ZERO, NOW).await;
    assert!(matches!(result, Err(BudgetError::Store(_))));
    store.save_limits(limits).await.unwrap();
    assert_eq!(store.limits().await.unwrap(), limits);
}

#[tokio::test]
async fn settling_a_lost_reservation_fails() {
    let (_dir, store) = new_store();
    let reservation = reserve(&store, cents(1), NOW).await.unwrap();
    store
        .write(|connection| Ok(connection.execute("DELETE FROM spending", [])?))
        .await
        .unwrap();
    assert!(store.settle(reservation, cents(1)).await.is_err());
}
