//! Messages that wait until the reply before them ends.

use std::fmt;

use domain::{Id, Part, QuoteRange};
use rusqlite::{Connection, OptionalExtension, params};

use crate::audit;
use crate::conversations::{NewMessage, Started, instance, question, read_id, start};
use crate::names::Name;
use crate::{ConversationError, Status, Store, StoreError};

/// In one conversation, also the ones that are held.
const MOST: usize = 10;

/// A message that waits.
#[derive(Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: Id,
    pub text: String,
    pub quotes: Vec<Part>,
    /// The model that it asks for.
    pub model_id: Option<Id>,
    /// It is not sent until the user says it.
    pub held: bool,
    /// Changes with the text.
    pub version: u32,
}

/// Without the text, which may be private.
impl fmt::Debug for Waiting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Waiting({})", self.id)
    }
}

/// What happened when a turn ended.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// `false` if it had already ended: the first end counts.
    pub first: bool,
    /// The turn of the next message, already open.
    pub next: Option<Id>,
}

/// What *send now* did.
#[derive(Debug, PartialEq, Eq)]
pub enum Hurried {
    /// Its turn is open.
    Started { turn_id: Id, instance_id: Id },
    /// It is the next one, when this turn ends.
    Next { running: Id, instance_id: Id },
}

type Answer<T> = Result<Result<T, ConversationError>, StoreError>;

impl Store {
    /// Saves a message of the user before anything is sent. It opens its turn, or it waits if
    /// another one runs.
    pub async fn send(&self, message: NewMessage) -> Result<Started, ConversationError> {
        self.write(move |connection| send(connection, &message))
            .await?
    }

    /// In the order in which they will be sent.
    pub async fn waiting(&self, instance_id: Id) -> Result<Vec<Waiting>, StoreError> {
        self.read(move |connection| {
            let mut found = Vec::new();
            for id in ids(connection, instance_id)? {
                let Some((message, held, version)) = read(connection, id)? else {
                    continue;
                };
                let mut quotes = question(connection, &message)?.unwrap_or_default();
                // The last part is the text.
                quotes.pop();
                found.push(Waiting {
                    id,
                    text: message.text,
                    quotes,
                    model_id: message.model_id,
                    held,
                    version,
                });
            }
            Ok(found)
        })
        .await
    }

    pub async fn waiting_message(&self, id: Id) -> Result<Option<NewMessage>, StoreError> {
        self.read(move |connection| Ok(read(connection, id)?.map(|(message, _, _)| message)))
            .await
    }

    /// The one that goes when the reply that is being written ends.
    pub async fn next_waiting(&self, instance_id: Id) -> Result<Option<NewMessage>, StoreError> {
        self.read(move |connection| first(connection, instance_id))
            .await
    }

    /// Until the user sends them.
    pub async fn hold_waiting(&self, instance_id: Id) -> Result<(), StoreError> {
        self.write(move |connection| set_all(connection, instance_id, "held"))
            .await
    }

    /// `version` is the one that the user was seeing. It returns the conversation.
    pub async fn edit_waiting(
        &self,
        id: Id,
        version: u32,
        text: String,
    ) -> Result<Id, ConversationError> {
        self.write(move |connection| {
            let Some((message, _, current)) = read(connection, id)? else {
                return Ok(Err(gone(connection, id)?));
            };
            if message.text != text {
                if current != version {
                    return Ok(Err(ConversationError::VersionConflict));
                }
                let sql = "UPDATE queued_messages SET body = ?2, version = version + 1
                           WHERE id = ?1";
                connection.execute(sql, [&id.to_string(), &text])?;
            }
            Ok(Ok(message.instance_id))
        })
        .await?
    }

    /// It returns the conversation, or `None` if the message was not there.
    pub async fn remove_waiting(&self, id: Id) -> Result<Option<Id>, ConversationError> {
        self.write(move |connection| {
            if let Some(instance_id) = remove(connection, id)? {
                return Ok(Ok(Some(instance_id)));
            }
            Ok(match gone(connection, id)? {
                ConversationError::NotFound => Ok(None),
                error => Err(error),
            })
        })
        .await?
    }

    /// Makes it the first, and the held ones wait again. If nothing runs, it opens its turn.
    pub async fn hurry(&self, id: Id) -> Result<Hurried, ConversationError> {
        self.write(move |connection| hurry(connection, id)).await?
    }

    /// Ends a turn, and any call of it that was lost. The first message that waits starts in the
    /// same step, or all are held if the turn did not end well.
    pub async fn finish_turn(&self, turn_id: Id, status: Status) -> Result<Ended, StoreError> {
        self.write(move |connection| finish(connection, turn_id, status))
            .await
    }
}

fn send(connection: &Connection, message: &NewMessage) -> Answer<Started> {
    if let Some((waiting, _, _)) = read(connection, message.id)? {
        let same = waiting.instance_id == message.instance_id;
        return Ok(same
            .then_some(Started::Waiting)
            .ok_or(ConversationError::Changed));
    }
    match start(connection, message)? {
        Err(ConversationError::Running) => {}
        other => return Ok(other),
    }
    if ids(connection, message.instance_id)?.len() >= MOST {
        return Ok(Err(ConversationError::QueueFull));
    }
    if let Err(error) = question(connection, message)? {
        return Ok(Err(error));
    }
    if let Some(model_id) = message.model_id {
        let sql = "SELECT 1 FROM models WHERE id = ?1 AND enabled = 1";
        let mut statement = connection.prepare_cached(sql)?;
        if !statement.exists([model_id.to_string()])? {
            return Ok(Err(ConversationError::UnknownModel));
        }
    }
    let id = message.id.to_string();
    connection.execute(
        "INSERT INTO queued_messages (id, instance_id, position, body, model_id, status, created_at)
         SELECT ?1, ?2, ifnull(max(position), 0) + 1, ?3, ?4, 'waiting', ?5
         FROM queued_messages WHERE instance_id = ?2",
        params![
            id,
            message.instance_id.to_string(),
            message.text,
            message.model_id.map(|id| id.to_string()),
            audit::now(),
        ],
    )?;
    let sql = "INSERT INTO queued_quotes
                   (queued_id, position, source_message_id, quote_start, quote_end)
               VALUES (?1, ?2, ?3, ?4, ?5)";
    let mut statement = connection.prepare_cached(sql)?;
    for (position, quote) in message.quotes.iter().enumerate() {
        let source = quote.message_id.to_string();
        statement.execute(params![id, position, source, quote.start, quote.end])?;
    }
    Ok(Ok(Started::Waiting))
}

/// In order.
fn ids(connection: &Connection, instance_id: Id) -> Result<Vec<Id>, StoreError> {
    let sql = "SELECT id FROM queued_messages WHERE instance_id = ?1 ORDER BY position";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([instance_id.to_string()])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(read_id(row, 0)?);
    }
    Ok(ids)
}

/// The message, whether it is held, and its version.
fn read(connection: &Connection, id: Id) -> Result<Option<(NewMessage, bool, u32)>, StoreError> {
    let sql = "SELECT instance_id, body, model_id, status = 'held', version
               FROM queued_messages WHERE id = ?1";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([id.to_string()])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let model: Option<String> = row.get(2)?;
    let model = model.map(|id| id.parse()).transpose();
    let message = NewMessage {
        id,
        instance_id: read_id(row, 0)?,
        text: row.get(1)?,
        quotes: quotes(connection, id)?,
        model_id: model.map_err(|_| StoreError::Invalid)?,
    };
    Ok(Some((message, row.get(3)?, row.get(4)?)))
}

fn quotes(connection: &Connection, id: Id) -> Result<Vec<QuoteRange>, StoreError> {
    let sql = "SELECT source_message_id, quote_start, quote_end FROM queued_quotes
               WHERE queued_id = ?1 ORDER BY position";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([id.to_string()])?;
    let mut quotes = Vec::new();
    while let Some(row) = rows.next()? {
        quotes.push(QuoteRange {
            message_id: read_id(row, 0)?,
            start: row.get(1)?,
            end: row.get(2)?,
        });
    }
    Ok(quotes)
}

/// Why a message does not wait.
fn gone(connection: &Connection, id: Id) -> Result<ConversationError, StoreError> {
    let mut statement = connection.prepare_cached("SELECT 1 FROM messages WHERE id = ?1")?;
    Ok(if statement.exists([id.to_string()])? {
        ConversationError::AlreadySent
    } else {
        ConversationError::NotFound
    })
}

fn remove(connection: &Connection, id: Id) -> Result<Option<Id>, StoreError> {
    let sql = "DELETE FROM queued_messages WHERE id = ?1 RETURNING instance_id";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([id.to_string()])?;
    let row = rows.next()?;
    row.map(|row| read_id(row, 0)).transpose()
}

fn hurry(connection: &Connection, id: Id) -> Answer<Hurried> {
    let Some((message, _, _)) = read(connection, id)? else {
        return Ok(Err(gone(connection, id)?));
    };
    let instance_id = message.instance_id;
    let instance = instance_id.to_string();
    connection.execute(
        "UPDATE queued_messages SET position =
             (SELECT min(position) FROM queued_messages WHERE instance_id = ?2) - 1
         WHERE id = ?1",
        [&id.to_string(), &instance],
    )?;
    let sql = "SELECT id FROM turns WHERE instance_id = ?1 AND status = 'running'";
    let running: Option<String> = connection
        .query_row(sql, [&instance], |row| row.get(0))
        .optional()?;
    let hurried = match running {
        Some(running) => Hurried::Next {
            running: running.parse().map_err(|_| StoreError::Invalid)?,
            instance_id,
        },
        None => match take(connection, &message)? {
            Ok(turn_id) => Hurried::Started {
                turn_id,
                instance_id,
            },
            Err(error) => return Ok(Err(error)),
        },
    };
    set_all(connection, instance_id, "waiting")?;
    Ok(Ok(hurried))
}

fn set_all(connection: &Connection, instance_id: Id, status: &str) -> Result<(), StoreError> {
    let sql = "UPDATE queued_messages SET status = ?2 WHERE instance_id = ?1";
    connection.execute(sql, [&instance_id.to_string(), status])?;
    Ok(())
}

/// Moves a message to its conversation, with the same identifier. On an error it stays as it was.
fn take(connection: &Connection, message: &NewMessage) -> Answer<Id> {
    match start(connection, message)? {
        Ok(Started::New { turn_id }) => {
            remove(connection, message.id)?;
            Ok(Ok(turn_id))
        }
        Ok(_) => Err(StoreError::Invalid),
        Err(error) => Ok(Err(error)),
    }
}

/// The first one that is not held.
fn first(connection: &Connection, instance_id: Id) -> Result<Option<NewMessage>, StoreError> {
    let sql = "SELECT id FROM queued_messages WHERE instance_id = ?1 AND status = 'waiting'
               ORDER BY position LIMIT 1";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([instance_id.to_string()])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let found = read(connection, read_id(row, 0)?)?;
    Ok(found.map(|(message, _, _)| message))
}

fn finish(connection: &Connection, turn_id: Id, status: Status) -> Result<Ended, StoreError> {
    let calls = "UPDATE model_calls SET status = 'interrupted'
                 WHERE turn_id = ?1 AND status = 'running'";
    connection.execute(calls, [turn_id.to_string()])?;
    let sql = "UPDATE turns SET status = ?2, finished_at = ?3
               WHERE id = ?1 AND status = 'running' RETURNING instance_id";
    let ended: Option<String> = connection
        .query_row(
            sql,
            params![turn_id.to_string(), status.name(), audit::now()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(instance_id) = ended else {
        return Ok(Ended::default());
    };
    let instance_id = instance_id.parse().map_err(|_| StoreError::Invalid)?;
    let mut ended = Ended {
        first: true,
        next: None,
    };
    if matches!(status, Status::Completed | Status::Stopped)
        && instance(connection, instance_id)?.is_some()
        && let Some(message) = first(connection, instance_id)?
    {
        ended.next = take(connection, &message)?.ok();
    }
    if ended.next.is_none() {
        set_all(connection, instance_id, "held")?;
    }
    Ok(ended)
}
