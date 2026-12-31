//! Calls to a model: saved before they start, and once when they end.

use std::fmt;

use domain::{Charged, ErrorKind, Id, Micros, Part, Prices, Replay, Role, StopReason, Usage};
use rusqlite::{Connection, OptionalExtension, params};

use crate::audit::{self, Actor, Entry};
use crate::budgets;
use crate::conversations::{MessageRow, save_parts};
use crate::names::Name;
use crate::{BudgetError, Millis, Status, Store, StoreError, allowed, catalog};

/// With what a call is made. A count of tokens is only valid for the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub model_id: Id,
    /// Of the harness.
    pub prompt_version: u32,
    /// Of the user. `None` without any.
    pub instruction_version: Option<u32>,
}

/// A call that runs. It ends once, with `finish_call`.
#[derive(Clone, Debug)]
#[must_use]
pub struct Call {
    pub id: Id,
    /// The reply.
    pub message_id: Id,
    prices: Prices,
    highest: Micros,
    spending_id: Id,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Budget(#[from] BudgetError),
    #[error("the project does not allow the provider of the model")]
    NotAllowed,
}

impl From<StoreError> for StartError {
    fn from(error: StoreError) -> Self {
        Self::Budget(error.into())
    }
}

/// How a call ended.
#[derive(Clone)]
pub struct CallEnd {
    pub parts: Vec<Part>,
    /// `None` if the provider did not say it.
    pub usage: Option<Usage>,
    pub status: Status,
    pub stop_reason: Option<StopReason>,
    /// The reason in the words of the provider.
    pub original_reason: Option<String>,
    pub error: Option<ErrorKind>,
    /// Only matters without usage.
    pub charged: Charged,
    pub replay: Option<Replay>,
    pub first_token_at: Option<Millis>,
    pub finished_at: Millis,
}

/// Without the words of the provider.
impl fmt::Debug for CallEnd {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("CallEnd");
        shown.field("status", &self.status);
        shown.field("error", &self.error);
        shown.finish_non_exhaustive()
    }
}

impl Store {
    /// Reserves `highest` and saves the call and its empty reply, all or nothing.
    /// `fallback_from` is the model that should have answered, if this one replaces it.
    pub async fn start_call(
        &self,
        turn_id: Id,
        highest: Micros,
        setup: Setup,
        fallback_from: Option<Id>,
        now: Millis,
    ) -> Result<Call, StartError> {
        self.write(move |connection| start(connection, turn_id, highest, setup, fallback_from, now))
            .await?
    }

    /// Saves the reply so far.
    pub async fn save_reply(&self, call: &Call, parts: Vec<Part>) -> Result<(), StoreError> {
        let message_id = call.message_id;
        self.write(move |connection| save_parts(connection, message_id, &parts))
            .await
    }

    /// Saves the end of the call, once. If it fails, nothing is saved and it can be tried again.
    pub async fn finish_call(&self, call: &Call, end: &CallEnd) -> Result<(), StoreError> {
        let (call, end) = (call.clone(), end.clone());
        self.write(move |connection| finish(connection, &call, &end))
            .await
    }

    /// Ends what ran when the app ended, as interrupted. Call it at the start, before anything
    /// runs. It returns the number of turns. The money reserved still counts, and the messages that
    /// waited are held.
    pub async fn recover(&self) -> Result<usize, StoreError> {
        self.write(|connection| {
            connection.execute(
                "UPDATE model_calls SET status = 'interrupted' WHERE status = 'running'",
                [],
            )?;
            connection.execute("UPDATE queued_messages SET status = 'held'", [])?;
            // A reply can have ended just before its turn.
            let turns = "UPDATE turns SET status = ifnull(
                             (SELECT status FROM model_calls AS last WHERE turn_id = turns.id
                                  AND status IN ('completed', 'stopped') AND seq =
                                      (SELECT max(seq) FROM model_calls WHERE turn_id = turns.id)),
                             'interrupted')
                         WHERE status = 'running'";
            Ok(connection.execute(turns, [])?)
        })
        .await
    }
}

fn start(
    connection: &Connection,
    turn_id: Id,
    highest: Micros,
    setup: Setup,
    fallback_from: Option<Id>,
    now: Millis,
) -> Result<Result<Call, StartError>, StoreError> {
    let sql = "SELECT instance_id FROM turns WHERE id = ?1 AND status = 'running'";
    let mut statement = connection.prepare_cached(sql)?;
    let instance_id = statement
        .query_row([turn_id.to_string()], |row| row.get::<_, String>(0))
        .optional()?;
    let instance_id = instance_id.and_then(|id| id.parse().ok());
    let instance_id: Id = instance_id.ok_or(StoreError::Invalid)?;
    let model = catalog::model(connection, setup.model_id, now)?.ok_or(StoreError::Invalid)?;
    // Here, so that a change of the user counts from the next call.
    if !allowed::allows(connection, instance_id, setup.model_id)? {
        return Ok(Err(StartError::NotAllowed));
    }
    let reservation = match budgets::reserve(connection, turn_id, highest, now)? {
        Ok(reservation) => reservation,
        Err(refusal) => return Ok(Err(refusal.into())),
    };
    let call = Call {
        id: Id::new(),
        message_id: Id::new(),
        prices: model.prices,
        highest,
        spending_id: reservation.id,
    };
    connection.execute(
        "INSERT INTO model_calls (id, turn_id, seq, model_id, price_id, spending_id,
                                  prompt_version, status, cost, cost_is_maximum, started_at,
                                  instruction_version, fallback_from)
         SELECT ?1, ?2, ifnull(max(seq), 0) + 1, ?3, ?4, ?5, ?6, 'running', ?7, 1, ?8, ?9, ?10
         FROM model_calls WHERE turn_id = ?2",
        params![
            call.id.to_string(),
            turn_id.to_string(),
            setup.model_id.to_string(),
            model.price_id.to_string(),
            call.spending_id.to_string(),
            setup.prompt_version,
            highest.get(),
            now,
            setup.instruction_version,
            fallback_from.map(|id| id.to_string()),
        ],
    )?;
    let reply = MessageRow {
        id: call.message_id,
        instance_id,
        turn_id,
        call_id: Some(call.id),
        role: Role::Assistant,
        complete: false,
        now,
    };
    reply.insert(connection)?;
    let entry = Entry {
        actor: Actor::Harness,
        action: "call_started",
        object_id: Some(format!("{} {}", call.id, model.name)),
        args_hash: None,
    };
    audit::append(connection, &entry)?;
    Ok(Ok(call))
}

const MAX_TOKENS: u64 = 1 << 32;

/// Ignores counts that make no sense. The provider sent them, so they can be anything.
fn credible(usage: Usage) -> Usage {
    let counts = [
        usage.input_uncached,
        usage.cache_read,
        usage.cache_write,
        usage.output,
        usage.reasoning,
    ];
    let fits = |count: u64| count <= MAX_TOKENS;
    if counts.into_iter().flatten().all(fits) {
        usage
    } else {
        Usage::default()
    }
}

fn finish(connection: &Connection, call: &Call, end: &CallEnd) -> Result<(), StoreError> {
    let usage = credible(end.usage.unwrap_or_default());
    let (cost, is_maximum) = match (call.prices.cost(&usage), end.charged) {
        (Some(cost), _) => (cost, false),
        (None, Charged::No) => (Micros::ZERO, false),
        (None, Charged::Unknown) => (call.highest, true),
    };
    budgets::settle(connection, call.spending_id, cost)?;
    // Before the call ends: afterwards, the reply cannot change.
    save_parts(connection, call.message_id, &end.parts)?;
    let complete = end.status == Status::Completed;
    connection.execute(
        "UPDATE messages SET complete = ?2 WHERE id = ?1",
        params![call.message_id.to_string(), complete],
    )?;
    if let Some(replay) = &end.replay {
        connection.execute(
            "INSERT INTO replay_records (model_call_id, format, body) VALUES (?1, ?2, ?3)",
            params![call.id.to_string(), replay.format, replay.body],
        )?;
    }
    let ended = connection
        .query_row(
            "UPDATE model_calls SET status = ?2, stop_reason = ?3, original_reason = ?4,
                 error_kind = ?5, input_uncached = ?6, cache_read = ?7, cache_write = ?8,
                 output = ?9, reasoning = ?10, cost = ?11, cost_is_maximum = ?12,
                 first_token_at = ?13, finished_at = ?14
             WHERE id = ?1 AND status = 'running' RETURNING 1",
            params![
                call.id.to_string(),
                end.status.name(),
                end.stop_reason.map(Name::name),
                end.original_reason,
                end.error.map(Name::name),
                usage.input_uncached,
                usage.cache_read,
                usage.cache_write,
                usage.output,
                usage.reasoning,
                cost.get(),
                is_maximum,
                end.first_token_at,
                end.finished_at,
            ],
            |_| Ok(()),
        )
        .optional()?;
    ended.ok_or(StoreError::Invalid)
}
