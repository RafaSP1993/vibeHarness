//! Conversations, their turns and their messages.

use std::fmt;

use domain::{
    ErrorKind, Id, Labels, Micros, Part, PartBody, Prices, QuoteRange, Replay, Role, StopReason,
    Usage,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::audit;
use crate::budgets::read_cost;
use crate::calls::Setup;
use crate::names::Name;
use crate::projects::clean_name;
use crate::{Millis, Store, StoreError};

const PAGE: usize = 50;
/// Letters of a title.
const TITLE: usize = 60;
pub(crate) const SCHEMA_VERSION: u32 = 1;

/// State of a turn or of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Completed,
    Failed,
    /// By the user.
    Stopped,
    /// The app ended before it did.
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: Id,
    pub provider: String,
    /// The one of the provider.
    pub name: String,
    pub shown_name: String,
    pub context_window: u64,
    pub price_id: Id,
    pub prices: Prices,
}

/// A conversation.
#[derive(Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: Id,
    pub project_id: Id,
    pub model_id: Id,
    /// Empty before the first message.
    pub title: String,
    /// Changes with the title that the user gives.
    pub version: u32,
    /// Of all that it has seen.
    pub labels: Labels,
    pub updated_at: Millis,
}

/// Without the title, which is the start of a message.
impl fmt::Debug for Instance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Instance({})", self.id)
    }
}

/// A message of the user.
#[derive(Clone)]
pub struct NewMessage {
    pub id: Id,
    pub instance_id: Id,
    pub text: String,
    pub quotes: Vec<QuoteRange>,
    /// The conversation uses it from now on. `None` for the one it has.
    pub model_id: Option<Id>,
}

impl NewMessage {
    pub fn new(id: Id, instance_id: Id, text: String) -> Self {
        Self {
            id,
            instance_id,
            text,
            quotes: Vec::new(),
            model_id: None,
        }
    }
}

/// A turn as the model has to see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastTurn {
    pub question: Vec<Part>,
    /// Of its last call.
    pub reply: Option<PastReply>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastReply {
    pub complete: bool,
    pub parts: Vec<Part>,
    pub setup: Setup,
    pub usage: Usage,
    pub replay: Option<Replay>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredMessage {
    pub id: Id,
    pub turn_id: Id,
    pub turn_status: Status,
    pub seq: i64,
    pub role: Role,
    /// `false` for a reply that was cut, or that is still being written.
    pub complete: bool,
    pub parts: Vec<Part>,
    pub created_at: Millis,
    /// Only for a reply.
    pub call: Option<StoredCall>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredCall {
    pub id: Id,
    /// The name that the user sees.
    pub model: String,
    pub status: Status,
    pub stop_reason: Option<StopReason>,
    pub error: Option<ErrorKind>,
    pub usage: Usage,
    pub cost: Micros,
    /// The real cost is not known, and this is the highest.
    pub cost_is_maximum: bool,
    pub started_at: Millis,
    pub first_token_at: Option<Millis>,
    pub finished_at: Option<Millis>,
}

/// A part of a list. `next` asks for the one that follows.
#[derive(Clone, Debug)]
pub struct Page<T, C> {
    pub items: Vec<T>,
    pub next: Option<C>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Started {
    New {
        turn_id: Id,
    },
    /// The message was already saved.
    Repeated {
        turn_id: Id,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ConversationError {
    #[error("the conversation has a turn running")]
    Running,
    #[error("it does not exist")]
    NotFound,
    #[error("only the last turn can be tried again")]
    NotTheLast,
    #[error("the turn ended well")]
    NothingToRetry,
    #[error("the identifier is already used for something else")]
    Changed,
    #[error("it was changed in another place")]
    VersionConflict,
    #[error("a quote is not of a complete message of the conversation")]
    BadQuote,
    #[error("the model cannot be chosen")]
    UnknownModel,
    #[error("the title is empty or too long")]
    BadTitle,
    #[error(transparent)]
    Store(#[from] StoreError),
}

type Answer<T> = Result<Result<T, ConversationError>, StoreError>;

impl Store {
    /// The models that can be chosen, with their price of today. The first one is the default.
    pub async fn models(&self) -> Result<Vec<Model>, StoreError> {
        self.read(|connection| models(connection, None)).await
    }

    /// A model, also if it can no longer be chosen.
    pub async fn model(&self, id: Id) -> Result<Option<Model>, StoreError> {
        self.read(move |connection| Ok(models(connection, Some(id))?.pop()))
            .await
    }

    /// With an identifier that exists, returns the same conversation.
    pub async fn create_instance(
        &self,
        id: Id,
        project_id: Id,
        model_id: Id,
    ) -> Result<Instance, ConversationError> {
        self.write(move |connection| create(connection, id, project_id, model_id))
            .await?
    }

    pub async fn instance(&self, id: Id) -> Result<Option<Instance>, StoreError> {
        self.read(move |connection| instance(connection, id)).await
    }

    /// `version` is the one that the user was seeing.
    pub async fn rename_instance(
        &self,
        id: Id,
        version: u32,
        title: &str,
    ) -> Result<Instance, ConversationError> {
        let title = clean_name(title).filter(|title| !title.is_empty());
        let title = title.ok_or(ConversationError::BadTitle)?;
        self.write(move |connection| rename(connection, id, version, &title))
            .await?
    }

    /// The conversations of a project, from the last one used.
    pub async fn instances(
        &self,
        project_id: Id,
        after: Option<(Millis, Id)>,
    ) -> Result<Page<Instance, (Millis, Id)>, StoreError> {
        self.read(move |connection| instances(connection, project_id, after))
            .await
    }

    /// The last messages before `before`, in order.
    pub async fn messages(
        &self,
        instance_id: Id,
        before: Option<i64>,
    ) -> Result<Page<StoredMessage, i64>, StoreError> {
        self.read(move |connection| messages(connection, instance_id, before))
            .await
    }

    /// Whether a message with this identifier is saved.
    pub async fn is_message(&self, id: Id) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1)";
        self.read(move |connection| {
            Ok(connection.query_row(sql, [id.to_string()], |row| row.get(0))?)
        })
        .await
    }

    /// The whole conversation, with the last attempt of each turn.
    pub async fn history(&self, instance_id: Id) -> Result<Vec<PastTurn>, StoreError> {
        self.read(move |connection| history(connection, instance_id))
            .await
    }

    /// Saves a message of the user and opens its turn, before anything is sent.
    pub async fn start_turn(&self, message: NewMessage) -> Result<Started, ConversationError> {
        self.write(move |connection| start(connection, message))
            .await?
    }

    /// The parts that a message of the user will have.
    pub async fn question(&self, message: &NewMessage) -> Result<Vec<Part>, ConversationError> {
        let message = message.clone();
        self.read(move |connection| question(connection, &message))
            .await?
    }

    /// Opens again the last turn, if it did not end well. It returns its conversation.
    pub async fn retry_turn(&self, turn_id: Id) -> Result<Id, ConversationError> {
        self.write(move |connection| retry(connection, turn_id))
            .await?
    }

    /// Ends a turn, and any call of it that was lost. `false` if it had already ended: the first end counts.
    pub async fn finish_turn(&self, turn_id: Id, status: Status) -> Result<bool, StoreError> {
        self.write(move |connection| {
            let calls = "UPDATE model_calls SET status = 'interrupted'
                         WHERE turn_id = ?1 AND status = 'running'";
            connection.execute(calls, [turn_id.to_string()])?;
            let sql = "UPDATE turns SET status = ?2, finished_at = ?3
                       WHERE id = ?1 AND status = 'running'";
            let values = params![turn_id.to_string(), status.name(), audit::now()];
            Ok(connection.execute(sql, values)? == 1)
        })
        .await
    }
}

/// One model, or all that can be chosen.
fn models(connection: &Connection, only: Option<Id>) -> Result<Vec<Model>, StoreError> {
    let sql = "SELECT models.id, providers.name, models.name, shown_name, context_window,
                      model_prices.id, input, cached, output
               FROM models
               JOIN providers ON providers.id = provider_id
               JOIN model_prices ON model_id = models.id
               WHERE iif(?2 IS NULL, enabled = 1, models.id = ?2) AND valid_from =
                   (SELECT max(valid_from) FROM model_prices
                    WHERE model_id = models.id AND valid_from <= ?1)
               ORDER BY models.id";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params![audit::now(), only.map(|id| id.to_string())])?;
    let mut models = Vec::new();
    while let Some(row) = rows.next()? {
        models.push(Model {
            id: read_id(row, 0)?,
            provider: row.get(1)?,
            name: row.get(2)?,
            shown_name: row.get(3)?,
            context_window: row.get(4)?,
            price_id: read_id(row, 5)?,
            prices: Prices {
                input: read_cost(row, 6)?,
                cached: read_cost(row, 7)?,
                output: read_cost(row, 8)?,
            },
        });
    }
    Ok(models)
}

fn create(connection: &Connection, id: Id, project_id: Id, model_id: Id) -> Answer<Instance> {
    if let Some(found) = instance(connection, id)? {
        let same = found.project_id == project_id && found.model_id == model_id;
        return Ok(same.then_some(found).ok_or(ConversationError::Changed));
    }
    let sql = "INSERT INTO instances
                   (id, project_id, kind, title, model_id, created_at, updated_at)
               SELECT ?1, projects.id, 'chat', '', models.id, ?4, ?4 FROM projects, models
               WHERE projects.id = ?2 AND deleting = 0 AND models.id = ?3 AND enabled = 1";
    let ids = [id, project_id, model_id].map(|id| id.to_string());
    connection.execute(sql, params![ids[0], ids[1], ids[2], audit::now()])?;
    Ok(instance(connection, id)?.ok_or(ConversationError::NotFound))
}

fn rename(connection: &Connection, id: Id, version: u32, title: &str) -> Answer<Instance> {
    let Some(before) = instance(connection, id)? else {
        return Ok(Err(ConversationError::NotFound));
    };
    if before.title == title {
        return Ok(Ok(before));
    }
    if before.version != version {
        return Ok(Err(ConversationError::VersionConflict));
    }
    let sql = "UPDATE instances SET title = ?2, version = version + 1 WHERE id = ?1";
    connection.execute(sql, [&id.to_string(), title])?;
    Ok(instance(connection, id)?.ok_or(ConversationError::NotFound))
}

const INSTANCE: &str = "SELECT id, project_id, model_id, title, has_private, has_untrusted,
                               updated_at, version FROM instances";

fn instance(connection: &Connection, id: Id) -> Result<Option<Instance>, StoreError> {
    let mut statement =
        connection.prepare_cached(&format!("{INSTANCE} WHERE id = ?1 AND deleting = 0"))?;
    let mut rows = statement.query([id.to_string()])?;
    rows.next()?.map(read_instance).transpose()
}

fn read_instance(row: &Row) -> Result<Instance, StoreError> {
    Ok(Instance {
        id: read_id(row, 0)?,
        project_id: read_id(row, 1)?,
        model_id: read_id(row, 2)?,
        title: row.get(3)?,
        labels: Labels {
            private: row.get(4)?,
            untrusted: row.get(5)?,
        },
        updated_at: row.get(6)?,
        version: row.get(7)?,
    })
}

fn instances(
    connection: &Connection,
    project_id: Id,
    after: Option<(Millis, Id)>,
) -> Result<Page<Instance, (Millis, Id)>, StoreError> {
    let sql = format!(
        "{INSTANCE} WHERE project_id = ?1 AND kind = 'chat' AND deleting = 0
             AND (?2 IS NULL OR (updated_at, id) < (?2, ?3))
         ORDER BY updated_at DESC, id DESC LIMIT ?4"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    let (time, id) = after.map(|(time, id)| (time, id.to_string())).unzip();
    let mut rows = statement.query(params![project_id.to_string(), time, id, PAGE + 1])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        items.push(read_instance(row)?);
    }
    let more = items.len() > PAGE;
    items.truncate(PAGE);
    let next = items.last().filter(|_| more);
    let next = next.map(|last| (last.updated_at, last.id));
    Ok(Page { items, next })
}

fn messages(
    connection: &Connection,
    instance_id: Id,
    before: Option<i64>,
) -> Result<Page<StoredMessage, i64>, StoreError> {
    let sql = "SELECT messages.id, messages.turn_id, turns.status, messages.seq, role, complete,
                      messages.created_at, calls.id, shown_name, calls.status, stop_reason,
                      error_kind, input_uncached, cache_read, cache_write, output, reasoning,
                      cost, cost_is_maximum, calls.started_at, first_token_at, calls.finished_at
               FROM messages
               JOIN turns ON turns.id = messages.turn_id
               LEFT JOIN model_calls AS calls ON calls.id = model_call_id
               LEFT JOIN models ON models.id = calls.model_id
               WHERE messages.instance_id = ?1 AND messages.seq < ?2
               ORDER BY messages.seq DESC LIMIT ?3";
    let mut statement = connection.prepare_cached(sql)?;
    let before = before.unwrap_or(i64::MAX);
    let mut rows = statement.query(params![instance_id.to_string(), before, PAGE + 1])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let id = read_id(row, 0)?;
        items.push(StoredMessage {
            id,
            turn_id: read_id(row, 1)?,
            turn_status: read_name(row, 2)?,
            seq: row.get(3)?,
            role: read_name(row, 4)?,
            complete: row.get(5)?,
            parts: parts(connection, id)?,
            created_at: row.get(6)?,
            call: match row.get::<_, Option<String>>(7)? {
                Some(_) => Some(read_call(row)?),
                None => None,
            },
        });
    }
    let more = items.len() > PAGE;
    items.truncate(PAGE);
    let next = items.last().filter(|_| more).map(|last| last.seq);
    items.reverse();
    Ok(Page { items, next })
}

fn history(connection: &Connection, instance_id: Id) -> Result<Vec<PastTurn>, StoreError> {
    let sql = "SELECT question.id, reply.id, reply.complete, input_uncached, cache_read,
                      cache_write, output, reasoning, format, replay_records.body,
                      call.model_id, call.prompt_version, call.instruction_version
               FROM turns
               JOIN messages AS question ON question.turn_id = turns.id AND question.role = 'user'
               LEFT JOIN model_calls AS call ON call.turn_id = turns.id AND call.seq =
                   (SELECT max(seq) FROM model_calls WHERE turn_id = turns.id)
               LEFT JOIN messages AS reply ON reply.model_call_id = call.id
               LEFT JOIN replay_records ON replay_records.model_call_id = call.id
               WHERE turns.instance_id = ?1 ORDER BY turns.seq";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([instance_id.to_string()])?;
    let mut turns = Vec::new();
    while let Some(row) = rows.next()? {
        let reply = if row.get_ref(1)? == ValueRef::Null {
            None
        } else {
            let format: Option<String> = row.get(8)?;
            let replay = match format {
                Some(format) => Some(Replay {
                    format,
                    body: row.get(9)?,
                }),
                None => None,
            };
            Some(PastReply {
                complete: row.get(2)?,
                parts: parts(connection, read_id(row, 1)?)?,
                setup: Setup {
                    model_id: read_id(row, 10)?,
                    prompt_version: row.get(11)?,
                    instruction_version: row.get(12)?,
                },
                usage: read_usage(row, 3)?,
                replay,
            })
        };
        turns.push(PastTurn {
            question: parts(connection, read_id(row, 0)?)?,
            reply,
        });
    }
    Ok(turns)
}

/// Reads five columns, from `first`.
fn read_usage(row: &Row, first: usize) -> Result<Usage, StoreError> {
    Ok(Usage {
        input_uncached: row.get(first)?,
        cache_read: row.get(first + 1)?,
        cache_write: row.get(first + 2)?,
        output: row.get(first + 3)?,
        reasoning: row.get(first + 4)?,
    })
}

fn read_call(row: &Row) -> Result<StoredCall, StoreError> {
    Ok(StoredCall {
        id: read_id(row, 7)?,
        model: row.get(8)?,
        status: read_name(row, 9)?,
        stop_reason: read_optional_name(row, 10)?,
        error: read_optional_name(row, 11)?,
        usage: read_usage(row, 12)?,
        cost: read_cost(row, 17)?,
        cost_is_maximum: row.get(18)?,
        started_at: row.get(19)?,
        first_token_at: row.get(20)?,
        finished_at: row.get(21)?,
    })
}

fn parts(connection: &Connection, message_id: Id) -> Result<Vec<Part>, StoreError> {
    let sql = "SELECT type, body, origin, authority, private, untrusted, source_message_id,
                      quote_start, quote_end FROM parts
               WHERE message_id = ?1 ORDER BY position";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([message_id.to_string()])?;
    let mut parts = Vec::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(1)?;
        let body = match row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)? {
            "text" => PartBody::Text(text),
            "reasoning" => PartBody::Reasoning(text),
            "refusal" => PartBody::Refusal(text),
            "quote" => PartBody::Quote {
                text,
                source: QuoteRange {
                    message_id: read_id(row, 6)?,
                    start: row.get(7)?,
                    end: row.get(8)?,
                },
            },
            _ => {
                let (provider, kind) = text.split_once('\n').ok_or(StoreError::Invalid)?;
                PartBody::Unknown {
                    provider: provider.into(),
                    kind: kind.into(),
                }
            }
        };
        let labels = Labels {
            private: row.get(4)?,
            untrusted: row.get(5)?,
        };
        let part = Part::restore(body, read_name(row, 2)?, read_name(row, 3)?, labels);
        parts.push(part.map_err(|_| StoreError::Invalid)?);
    }
    Ok(parts)
}

/// Saves the parts of a message, over the ones it had, and gives their labels to the conversation.
pub(crate) fn save_parts(
    connection: &Connection,
    message_id: Id,
    parts: &[Part],
) -> Result<(), StoreError> {
    let sql = "INSERT INTO parts
                   (message_id, position, type, origin, authority, private, untrusted, body,
                    source_message_id, quote_start, quote_end)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
               ON CONFLICT DO UPDATE SET type = excluded.type, origin = excluded.origin,
                   authority = excluded.authority, body = excluded.body,
                   private = excluded.private, untrusted = excluded.untrusted,
                   source_message_id = excluded.source_message_id,
                   quote_start = excluded.quote_start, quote_end = excluded.quote_end";
    let mut statement = connection.prepare_cached(sql)?;
    let mut seen = Labels::default();
    for (position, part) in parts.iter().enumerate() {
        let joined;
        let (kind, body) = match part.body() {
            PartBody::Text(text) => ("text", text),
            PartBody::Reasoning(text) => ("reasoning", text),
            PartBody::Refusal(text) => ("refusal", text),
            PartBody::Unknown { provider, kind } => {
                joined = format!("{provider}\n{kind}");
                ("unknown", &joined)
            }
            PartBody::Quote { text, .. } => ("quote", text),
        };
        let source = match part.body() {
            PartBody::Quote { source, .. } => Some(source),
            _ => None,
        };
        let labels = part.labels();
        statement.execute(params![
            message_id.to_string(),
            position,
            kind,
            part.origin().name(),
            part.authority().name(),
            labels.private,
            labels.untrusted,
            body,
            source.map(|source| source.message_id.to_string()),
            source.map(|source| source.start),
            source.map(|source| source.end),
        ])?;
        seen = seen.join(labels);
    }
    let sql = "DELETE FROM parts WHERE message_id = ?1 AND position >= ?2 AND EXISTS (
                   SELECT 1 FROM messages JOIN model_calls ON model_calls.id = model_call_id
                   WHERE messages.id = ?1 AND status = 'running')";
    let mut statement = connection.prepare_cached(sql)?;
    statement.execute(params![message_id.to_string(), parts.len()])?;
    let sql = "UPDATE instances SET has_private = max(has_private, ?2),
                   has_untrusted = max(has_untrusted, ?3)
               WHERE id = (SELECT instance_id FROM messages WHERE id = ?1)";
    let mut statement = connection.prepare_cached(sql)?;
    statement.execute(params![
        message_id.to_string(),
        seen.private,
        seen.untrusted
    ])?;
    Ok(())
}

const MOST_QUOTES: usize = 10;

fn question(connection: &Connection, message: &NewMessage) -> Answer<Vec<Part>> {
    if message.quotes.len() > MOST_QUOTES {
        return Ok(Err(ConversationError::BadQuote));
    }
    let mut question = Vec::new();
    for range in &message.quotes {
        match quote(connection, message.instance_id, *range)? {
            Some(part) => question.push(part),
            None => return Ok(Err(ConversationError::BadQuote)),
        }
    }
    question.push(Part::from_user(message.text.clone()));
    Ok(Ok(question))
}

/// Copies the text and its labels from the saved message.
fn quote(
    connection: &Connection,
    instance_id: Id,
    range: QuoteRange,
) -> Result<Option<Part>, StoreError> {
    let sql = "SELECT 1 FROM messages WHERE id = ?1 AND instance_id = ?2 AND complete = 1";
    let mut statement = connection.prepare_cached(sql)?;
    let ids = [range.message_id, instance_id].map(|id| id.to_string());
    if range.start >= range.end || !statement.exists(ids)? {
        return Ok(None);
    }
    let mut all = String::new();
    let mut labels = Labels::default();
    let mut origin = None;
    for part in parts(connection, range.message_id)? {
        if let PartBody::Text(text) = part.body() {
            all.push_str(text);
            labels = labels.join(part.labels());
            origin = Some(part.origin());
        }
    }
    let (start, end) = (range.start as usize, range.end as usize);
    let text: String = all.chars().skip(start).take(end - start).collect();
    let whole = text.chars().count() == end - start;
    let origin = origin.filter(|_| whole);
    Ok(origin.map(|origin| Part::quote(text, range, origin, labels)))
}

fn start(connection: &Connection, message: NewMessage) -> Answer<Started> {
    let (message_id, instance_id) = (message.id, message.instance_id);
    let sql = "SELECT turn_id, instance_id, role FROM messages WHERE id = ?1";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([message_id.to_string()])?;
    let question = question(connection, &message)?;
    if let Some(row) = rows.next()? {
        let saved = parts(connection, message_id)?;
        let same = read_id(row, 1)? == instance_id
            && read_name::<Role>(row, 2)? == Role::User
            && question.is_ok_and(|question| question == saved);
        let turn_id = read_id(row, 0)?;
        let started = same.then_some(Started::Repeated { turn_id });
        return Ok(started.ok_or(ConversationError::Changed));
    }
    let Some(instance) = instance(connection, instance_id)? else {
        return Ok(Err(ConversationError::NotFound));
    };
    if is_running(connection, instance_id)? {
        return Ok(Err(ConversationError::Running));
    }
    let question = match question {
        Ok(question) => question,
        Err(error) => return Ok(Err(error)),
    };
    // The one that it already has can be used, also if it can no longer be chosen.
    let model_id = message.model_id.unwrap_or(instance.model_id);
    let enabled = "SELECT 1 FROM models WHERE id = ?1 AND enabled = 1";
    let mut enabled = connection.prepare_cached(enabled)?;
    if model_id != instance.model_id && !enabled.exists([model_id.to_string()])? {
        return Ok(Err(ConversationError::UnknownModel));
    }
    let now = audit::now();
    let turn_id = Id::new();
    connection.execute(
        "INSERT INTO turns (id, instance_id, seq, status, started_at)
         SELECT ?1, ?2, ifnull(max(seq), 0) + 1, 'running', ?3 FROM turns WHERE instance_id = ?2",
        params![turn_id.to_string(), instance_id.to_string(), now],
    )?;
    let row = MessageRow {
        id: message_id,
        instance_id,
        turn_id,
        call_id: None,
        role: Role::User,
        complete: false,
        now,
    };
    row.insert(connection)?;
    let title = if instance.title.is_empty() {
        title(&message.text)
    } else {
        instance.title
    };
    save_parts(connection, message_id, &question)?;
    connection.execute(
        "UPDATE messages SET complete = 1 WHERE id = ?1",
        [message_id.to_string()],
    )?;
    connection.execute(
        "UPDATE instances SET title = ?2, updated_at = ?3, model_id = ?4 WHERE id = ?1",
        params![instance_id.to_string(), title, now, model_id.to_string()],
    )?;
    Ok(Ok(Started::New { turn_id }))
}

pub(crate) struct MessageRow {
    pub(crate) id: Id,
    pub(crate) instance_id: Id,
    pub(crate) turn_id: Id,
    pub(crate) call_id: Option<Id>,
    pub(crate) role: Role,
    pub(crate) complete: bool,
    pub(crate) now: Millis,
}

impl MessageRow {
    /// Adds it at the end of the conversation.
    pub(crate) fn insert(&self, connection: &Connection) -> Result<(), StoreError> {
        connection.execute(
            "INSERT INTO messages (id, instance_id, turn_id, model_call_id, seq, role, complete,
                                   schema_version, created_at)
             SELECT ?1, ?2, ?3, ?4, ifnull(max(seq), 0) + 1, ?5, ?6, ?7, ?8
             FROM messages WHERE instance_id = ?2",
            params![
                self.id.to_string(),
                self.instance_id.to_string(),
                self.turn_id.to_string(),
                self.call_id.map(|id| id.to_string()),
                self.role.name(),
                self.complete,
                SCHEMA_VERSION,
                self.now,
            ],
        )?;
        Ok(())
    }
}

/// The start of the first message, in one line.
fn title(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let line = words.join(" ");
    match line.char_indices().nth(TITLE) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn is_running(connection: &Connection, instance_id: Id) -> Result<bool, StoreError> {
    let sql = "SELECT 1 FROM turns WHERE instance_id = ?1 AND status = 'running'";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.exists([instance_id.to_string()])?)
}

fn retry(connection: &Connection, turn_id: Id) -> Answer<Id> {
    let sql = "SELECT instance_id, status,
                      seq = (SELECT max(seq) FROM turns WHERE instance_id = this.instance_id)
               FROM turns AS this WHERE id = ?1";
    let found = connection
        .query_row(sql, [turn_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })
        .optional()?;
    let Some((instance_id, status, is_last)) = found else {
        return Ok(Err(ConversationError::NotFound));
    };
    if !is_last {
        return Ok(Err(ConversationError::NotTheLast));
    }
    match Status::read(&status)? {
        Status::Running => return Ok(Err(ConversationError::Running)),
        Status::Completed => return Ok(Err(ConversationError::NothingToRetry)),
        Status::Failed | Status::Stopped | Status::Interrupted => {}
    }
    connection.execute(
        "UPDATE turns SET status = 'running', finished_at = NULL WHERE id = ?1",
        [turn_id.to_string()],
    )?;
    connection.execute(
        "UPDATE instances SET updated_at = ?2 WHERE id = ?1",
        params![instance_id, audit::now()],
    )?;
    Ok(Ok(instance_id.parse().map_err(|_| StoreError::Invalid)?))
}

pub(crate) fn read_id(row: &Row, index: usize) -> Result<Id, StoreError> {
    let text = row
        .get_ref(index)?
        .as_str()
        .map_err(rusqlite::Error::from)?;
    text.parse().map_err(|_| StoreError::Invalid)
}

fn read_name<T: Name>(row: &Row, index: usize) -> Result<T, StoreError> {
    T::read(
        row.get_ref(index)?
            .as_str()
            .map_err(rusqlite::Error::from)?,
    )
}

fn read_optional_name<T: Name>(row: &Row, index: usize) -> Result<Option<T>, StoreError> {
    let text: Option<String> = row.get(index)?;
    text.map(|text| T::read(&text)).transpose()
}
