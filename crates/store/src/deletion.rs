//! Deletes conversations and projects. First they are marked and nobody sees them any more, and
//! then they are deleted one by one, so that the other writes do not wait.

use std::time::Duration;

use domain::Id;
use rusqlite::{Connection, OptionalExtension, params};

use crate::audit::{self, Actor, Entry};
use crate::conversations::read_id;
use crate::projects::record;
use crate::{ConversationError, Millis, ProjectError, Store, StoreError};

/// The ones that were last used before `?1`.
const UNUSED: &str = "deleting = 0 AND kind = 'chat' AND updated_at < ?1
    AND NOT EXISTS (SELECT 1 FROM turns WHERE instance_id = instances.id AND status = 'running')
    AND NOT EXISTS (SELECT 1 FROM queued_messages WHERE instance_id = instances.id)";
const DAY: Millis = 24 * 60 * 60 * 1000;
/// Writes wait for as long as this at most.
const LOG_WAIT: Duration = Duration::from_millis(200);

/// How long the conversations that nobody uses are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Retention {
    #[default]
    Forever,
    Days(u16),
}

impl Retention {
    /// The days that can be chosen.
    pub const DAYS: [u16; 4] = [30, 90, 180, 365];
}

impl Store {
    /// Nobody sees the conversation from now on.
    pub async fn mark_instance(&self, id: Id) -> Result<(), ConversationError> {
        self.write(move |connection| {
            let sql = "UPDATE instances SET deleting = 1 WHERE id = ?1 AND deleting = 0";
            if connection.execute(sql, [id.to_string()])? == 0 {
                return Ok(Err(ConversationError::NotFound));
            }
            record(connection, "conversation_deleted", id, None)?;
            Ok(Ok(()))
        })
        .await?
    }

    /// Nobody sees the project or its conversations from now on. It returns the ones where a reply
    /// is being written.
    pub async fn mark_project(&self, id: Id) -> Result<Vec<Id>, ProjectError> {
        self.write(move |connection| mark_project(connection, id))
            .await?
    }

    /// Deletes one marked conversation, or one project without any left. `false` if there is
    /// nothing to do. It leaves for later the ones where a reply is being written.
    pub async fn delete_next_marked(&self) -> Result<bool, StoreError> {
        self.write(delete_next).await
    }

    /// Marks the conversations that nobody has used for as long as the user chose, except the ones
    /// with a reply or messages that wait. It returns how many.
    pub async fn mark_expired(&self, now: Millis) -> Result<usize, StoreError> {
        self.write(move |connection| {
            let Retention::Days(days) = retention(connection)? else {
                return Ok(0);
            };
            let limit = now - Millis::from(days) * DAY;
            let sql = format!("UPDATE instances SET deleting = 1 WHERE {UNUSED} RETURNING id");
            let marked = read_ids(connection, &sql, limit)?;
            for id in &marked {
                record(connection, "conversation_expired", *id, None)?;
            }
            Ok(marked.len())
        })
        .await
    }

    /// How many conversations nobody has used for so many days.
    pub async fn count_expired(&self, days: u16, now: Millis) -> Result<u32, StoreError> {
        self.read(move |connection| {
            let sql = format!("SELECT count(*) FROM instances WHERE {UNUSED}");
            let limit = now - Millis::from(days) * DAY;
            Ok(connection.query_row(&sql, [limit], |row| row.get(0))?)
        })
        .await
    }

    pub async fn retention(&self) -> Result<Retention, StoreError> {
        self.read(retention).await
    }

    pub async fn save_retention(&self, retention: Retention) -> Result<(), StoreError> {
        self.write(move |connection| {
            let days = match retention {
                Retention::Forever => String::new(),
                Retention::Days(days) => days.to_string(),
            };
            let sql = "INSERT OR REPLACE INTO app_info (key, value) VALUES ('retention_days', ?1)";
            connection.execute(sql, [days])?;
            let entry = Entry {
                actor: Actor::User,
                action: "retention_saved",
                object_id: None,
                args_hash: None,
            };
            audit::append(connection, &entry)
        })
        .await
    }

    /// Empties the log of SQLite, which can still have what was deleted. `false` if someone is
    /// reading: try again later.
    pub async fn empty_log(&self) -> Result<bool, StoreError> {
        self.read(|connection| {
            let path = connection.path().ok_or(StoreError::Invalid)?;
            // The writer is always in a transaction, where this is not possible.
            let connection = Connection::open(path)?;
            connection.busy_timeout(LOG_WAIT)?;
            let sql = "PRAGMA wal_checkpoint(TRUNCATE)";
            let busy: bool = connection.query_row(sql, [], |row| row.get(0))?;
            Ok(!busy)
        })
        .await
    }
}

fn retention(connection: &Connection) -> Result<Retention, StoreError> {
    let sql = "SELECT value FROM app_info WHERE key = 'retention_days'";
    let days: Option<String> = connection.query_row(sql, [], |row| row.get(0)).optional()?;
    // With something strange, nothing is deleted.
    let days = days.and_then(|days| days.parse().ok());
    let days = days.filter(|days| Retention::DAYS.contains(days));
    Ok(days.map_or(Retention::Forever, Retention::Days))
}

fn read_ids(
    connection: &Connection,
    sql: &str,
    value: impl rusqlite::ToSql,
) -> Result<Vec<Id>, StoreError> {
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([value])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(read_id(row, 0)?);
    }
    Ok(ids)
}

fn mark_project(
    connection: &Connection,
    id: Id,
) -> Result<Result<Vec<Id>, ProjectError>, StoreError> {
    let sql = "SELECT count(*), ifnull(sum(id = ?1), 0) FROM projects WHERE deleting = 0";
    let (all, found): (i64, bool) =
        connection.query_row(sql, [id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?;
    if !found {
        return Ok(Err(ProjectError::NotFound));
    }
    if all == 1 {
        return Ok(Err(ProjectError::LastProject));
    }
    let project = id.to_string();
    connection.execute("UPDATE projects SET deleting = 1 WHERE id = ?1", [&project])?;
    connection.execute(
        "UPDATE instances SET deleting = 1 WHERE project_id = ?1",
        [&project],
    )?;
    record(connection, "project_deleted", id, None)?;
    let sql = "SELECT instances.id FROM instances JOIN turns ON turns.instance_id = instances.id
               WHERE project_id = ?1 AND status = 'running'";
    read_ids(connection, sql, id.to_string()).map(Ok)
}

fn delete_next(connection: &Connection) -> Result<bool, StoreError> {
    let sql = "SELECT id FROM instances WHERE deleting = 1 AND NOT EXISTS
                   (SELECT 1 FROM turns WHERE instance_id = instances.id AND status = 'running')
               LIMIT 1";
    let next = |sql| connection.query_row(sql, [], |row| row.get::<_, String>(0));
    if let Some(id) = next(sql).optional()? {
        save_totals(connection, &id)?;
        connection.execute("DELETE FROM approvals WHERE instance_id = ?1", [&id])?;
        connection.execute("DELETE FROM instances WHERE id = ?1", [&id])?;
        return Ok(true);
    }
    let sql = "SELECT id FROM projects WHERE deleting = 1 AND NOT EXISTS
                   (SELECT 1 FROM instances WHERE project_id = projects.id) LIMIT 1";
    if let Some(id) = next(sql).optional()? {
        connection.execute("DELETE FROM projects WHERE id = ?1", [&id])?;
        return Ok(true);
    }
    Ok(false)
}

/// Adds the calls of a conversation to the totals that stay.
fn save_totals(connection: &Connection, instance_id: &str) -> Result<(), StoreError> {
    let sql = "INSERT INTO usage_history
                   (day, project_id, model_id, calls, errors, input_uncached, cache_read,
                    cache_write, output, reasoning, cost, has_maximum)
               SELECT date(calls.started_at / 1000, 'unixepoch', 'localtime') AS day,
                      project_id, calls.model_id, count(*), sum(calls.status = 'failed'),
                      sum(ifnull(input_uncached, 0)), sum(ifnull(cache_read, 0)),
                      sum(ifnull(cache_write, 0)), sum(ifnull(output, 0)),
                      sum(ifnull(reasoning, 0)), sum(cost),
                      max(cost_is_maximum)
               FROM model_calls AS calls
               JOIN turns ON turns.id = calls.turn_id
               JOIN instances ON instances.id = turns.instance_id
               WHERE instances.id = ?1
               GROUP BY day, project_id, calls.model_id
               ON CONFLICT DO UPDATE SET calls = calls + excluded.calls,
                   errors = errors + excluded.errors,
                   input_uncached = input_uncached + excluded.input_uncached,
                   cache_read = cache_read + excluded.cache_read,
                   cache_write = cache_write + excluded.cache_write,
                   output = output + excluded.output,
                   reasoning = reasoning + excluded.reasoning,
                   cost = cost + excluded.cost,
                   has_maximum = max(has_maximum, excluded.has_maximum)";
    connection.execute(sql, params![instance_id])?;
    Ok(())
}
