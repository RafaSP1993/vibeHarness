//! Spending limits. The highest cost of a call is reserved before it, so that a loop or
//! several calls at once cannot pass them.

use domain::{Id, Micros};
use rusqlite::{Connection, Row, params};

use crate::audit::{self, Actor, Entry};
use crate::{Millis, Store, StoreError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `None` is no limit. Zero stops every call that costs money.
    pub turn_cost: Option<Micros>,
    /// Always there: it stops loops.
    pub turn_calls: u32,
    pub day_cost: Option<Micros>,
}

/// Money of one day, with what is reserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaySpending {
    /// The day of the computer: `2026-12-28`.
    pub date: String,
    pub used: Micros,
    pub limit: Option<Micros>,
}

/// The cost of one call, as it is saved.
#[derive(Clone, Debug)]
pub struct Spent {
    id: String,
    turn_id: String,
    day: String,
    state: String,
    cost: i64,
    created_at: Millis,
}

/// The limit that refused a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    TurnCalls,
    TurnCost,
    DayCost,
}

/// Money set aside for one call. Without `settle` it counts in full, also after a crash.
#[derive(Debug)]
#[must_use]
pub struct Reservation {
    pub(crate) id: Id,
}

#[derive(Debug, thiserror::Error)]
pub enum BudgetError {
    /// `limit` and `used` are calls, or millionths of a US dollar.
    #[error("the spending limit was reached: {scope:?}, {used} of {limit} used")]
    Exceeded { scope: Scope, limit: i64, used: i64 },
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Store {
    pub async fn limits(&self) -> Result<Limits, StoreError> {
        self.read(limits).await
    }

    pub async fn day_spending(&self, now: Millis) -> Result<DaySpending, StoreError> {
        self.read(move |connection| {
            let date = local_day(connection, now)?;
            Ok(DaySpending {
                used: used(connection, "day", &date)?.cost,
                limit: limits(connection)?.day_cost,
                date,
            })
        })
        .await
    }

    /// All that was spent on the day of `now`, to join it with other data.
    pub async fn spent_on(&self, now: Millis) -> Result<Vec<Spent>, StoreError> {
        self.read(move |connection| {
            let sql = "SELECT id, turn_id, day, state, cost, created_at FROM spending
                       WHERE day = ?1";
            let day = local_day(connection, now)?;
            let mut statement = connection.prepare(sql)?;
            let read = |row: &Row<'_>| {
                Ok(Spent {
                    id: row.get(0)?,
                    turn_id: row.get(1)?,
                    day: row.get(2)?,
                    state: row.get(3)?,
                    cost: row.get(4)?,
                    created_at: row.get(5)?,
                })
            };
            let rows = statement.query_map([day], read)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
    }

    /// Adds what is missing. The same call is never counted twice.
    pub async fn add_spent(&self, spent: Vec<Spent>) -> Result<(), StoreError> {
        self.write(move |connection| {
            let sql = "INSERT INTO spending (id, turn_id, day, state, cost, created_at)
                       VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                       ON CONFLICT (id) DO UPDATE SET state = ?4, cost = ?5";
            let mut statement = connection.prepare(sql)?;
            for one in &spent {
                statement.execute(params![
                    one.id,
                    one.turn_id,
                    one.day,
                    one.state,
                    one.cost,
                    one.created_at
                ])?;
            }
            Ok(())
        })
        .await
    }

    pub async fn save_limits(&self, limits: Limits) -> Result<(), StoreError> {
        self.write(move |connection| save_limits(connection, limits))
            .await
    }

    /// Call it before a request to a model, with the highest cost it can have.
    pub async fn reserve(
        &self,
        turn_id: Id,
        max_cost: Micros,
        now: Millis,
    ) -> Result<Reservation, BudgetError> {
        self.write(move |connection| reserve(connection, turn_id, max_cost, now))
            .await?
    }

    /// Replaces the reserved cost with the real one.
    pub async fn settle(&self, reservation: Reservation, cost: Micros) -> Result<(), StoreError> {
        self.write(move |connection| settle(connection, reservation.id, cost))
            .await
    }
}

fn limits(connection: &Connection) -> Result<Limits, StoreError> {
    let sql = "SELECT turn.max_cost, turn.max_calls, day.max_cost
               FROM budgets AS turn, budgets AS day
               WHERE turn.scope = 'turn' AND day.scope = 'day'";
    let limits = connection.query_row(sql, [], |row| {
        Ok(Limits {
            turn_cost: read_limit(row, 0)?,
            turn_calls: row.get(1)?,
            day_cost: read_limit(row, 2)?,
        })
    })?;
    Ok(limits)
}

fn save_limits(connection: &Connection, limits: Limits) -> Result<(), StoreError> {
    let sql = "INSERT OR REPLACE INTO budgets (scope, max_cost, max_calls) VALUES (?1, ?2, ?3)";
    let turn_cost = limits.turn_cost.map(Micros::get);
    connection.execute(sql, params!["turn", turn_cost, limits.turn_calls])?;
    let day_cost = limits.day_cost.map(Micros::get);
    connection.execute(sql, params!["day", day_cost, None::<u32>])?;
    let entry = Entry {
        actor: Actor::User,
        action: "limits_saved",
        object_id: None,
        args_hash: None,
    };
    audit::append(connection, &entry)
}

/// The check and the insertion share a transaction, so two calls cannot use the same money.
pub(crate) fn reserve(
    connection: &Connection,
    turn_id: Id,
    max_cost: Micros,
    now: Millis,
) -> Result<Result<Reservation, BudgetError>, StoreError> {
    let limits = limits(connection)?;
    let turn_id = turn_id.to_string();
    let day = local_day(connection, now)?;
    let turn = used(connection, "turn_id", &turn_id)?;
    let today = used(connection, "day", &day)?;

    let exceeded = |scope, limit, used| Ok(Err(BudgetError::Exceeded { scope, limit, used }));
    if turn.calls >= i64::from(limits.turn_calls) {
        return exceeded(Scope::TurnCalls, limits.turn_calls.into(), turn.calls);
    }
    // A free call is only counted: no money can stop it.
    if max_cost > Micros::ZERO {
        for (scope, limit, used) in [
            (Scope::DayCost, limits.day_cost, today.cost),
            (Scope::TurnCost, limits.turn_cost, turn.cost),
        ] {
            if let Some(limit) = limit
                && used.saturating_add(max_cost) > limit
            {
                return exceeded(scope, limit.get(), used.get());
            }
        }
    }

    let id = Id::new();
    connection.execute(
        "INSERT INTO spending (id, turn_id, day, state, cost, created_at)
         VALUES (?1, ?2, ?3, 'reserved', ?4, ?5)",
        params![id.to_string(), turn_id, day, max_cost.get(), now],
    )?;
    Ok(Ok(Reservation { id }))
}

pub(crate) fn settle(connection: &Connection, id: Id, cost: Micros) -> Result<(), StoreError> {
    let changed = connection.execute(
        "UPDATE spending SET state = 'settled', cost = ?2 WHERE id = ?1 AND state = 'reserved'",
        params![id.to_string(), cost.get()],
    )?;
    if changed != 1 {
        return Err(rusqlite::Error::StatementChangedRows(changed).into());
    }
    Ok(())
}

fn local_day(connection: &Connection, now: Millis) -> Result<String, StoreError> {
    let sql = "SELECT date(?1, 'unixepoch', 'localtime')";
    Ok(connection.query_row(sql, [now.div_euclid(1000)], |row| row.get(0))?)
}

struct Used {
    calls: i64,
    cost: Micros,
}

/// Adds up here, because `sum` in SQLite fails when it overflows.
fn used(connection: &Connection, column: &'static str, value: &str) -> Result<Used, StoreError> {
    let sql = format!("SELECT cost FROM spending WHERE {column} = ?1");
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query([value])?;
    let mut used = Used {
        calls: 0,
        cost: Micros::ZERO,
    };
    while let Some(row) = rows.next()? {
        used.calls += 1;
        used.cost = used.cost.saturating_add(read_cost(row, 0)?);
    }
    Ok(used)
}

pub(crate) fn read_cost(row: &Row, index: usize) -> rusqlite::Result<Micros> {
    to_micros(index, row.get(index)?)
}

fn read_limit(row: &Row, index: usize) -> rusqlite::Result<Option<Micros>> {
    let value: Option<i64> = row.get(index)?;
    value.map(|value| to_micros(index, value)).transpose()
}

fn to_micros(index: usize, value: i64) -> rusqlite::Result<Micros> {
    Micros::new(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}
