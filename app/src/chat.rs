//! Commands of the conversations. They take only what the user can choose: who wrote a message and
//! what it has seen are set by the core.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::{ErrorKind, Id, Origin, Part, PartBody, PartKind, QuoteRange, Role, Usage};
use engine::{
    Engine, MAX_MESSAGE, NewMessage, Refusal, SendError, Subscription, SubscriptionId, Update,
    Updates,
};
use providers::Providers;
use serde::{Deserialize, Serialize};
use store::{ConversationError, Instance, Scope, Started, Status, StoreError, StoredMessage};
use tauri::State;
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tokio::sync::watch;
use ts_rs::TS;

use crate::log;
use crate::projects::problem;
use crate::protected::Keys;
use crate::status::{AppError, Database};

/// Quitting does not wait longer than this for the replies to end.
const STOP_LIMIT: Duration = Duration::from_secs(3);
/// The most updates that the window can have without reading. The others wait in the engine, which
/// has a limit.
const UNREAD: u64 = 200;

/// The conversations. Without a database there are none.
pub(crate) struct Chat {
    engine: Option<Engine>,
    updates: Updates,
    window: Mutex<Option<Window>>,
}

/// The channel of the main window.
struct Window {
    id: SubscriptionId,
    task: JoinHandle<()>,
    #[cfg(any(windows, test))]
    channel: Channel<ChatUpdate>,
    /// How many updates it has read.
    read: watch::Sender<u64>,
}

impl Chat {
    /// Also ends the turns that an earlier run left open.
    pub(crate) async fn open(database: &Database, providers: Providers) -> Self {
        let updates = Updates::default();
        let mut engine = None;
        if let Ok(store) = database.store() {
            match store.recover().await {
                Ok(turns) => {
                    if turns > 0 {
                        let fields = [("turns", log::Value::Number(turns as i64))];
                        log::write(log::Level::Info, "turns_interrupted", &fields);
                    }
                    let ready = Engine::new(store.clone(), providers, updates.clone());
                    ready.start_deleting();
                    engine = Some(ready);
                }
                // With turns open for ever, it is better to say that something is wrong.
                Err(error) => drop(database.failed(&error)),
            }
        }
        Self {
            engine,
            updates,
            window: Mutex::default(),
        }
    }

    /// Ends the replies and saves their text.
    pub(crate) async fn close(&self) {
        if let Some(engine) = &self.engine
            && tokio::time::timeout(STOP_LIMIT, engine.shut_down())
                .await
                .is_err()
        {
            log::write(log::Level::Error, "turns_not_ended", &[]);
        }
    }

    #[cfg(windows)]
    pub(crate) fn updates(&self) -> &Updates {
        &self.updates
    }

    pub(crate) fn started(&self) -> Option<Engine> {
        self.engine.clone()
    }

    pub(crate) fn engine(&self, database: &Database) -> Result<&Engine, AppError> {
        match &self.engine {
            Some(engine) => Ok(engine),
            None => Err(database
                .store()
                .err()
                .unwrap_or_else(|| database.failed(&StoreError::Closed))),
        }
    }
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ModelChoice {
    id: String,
    name: String,
    provider: String,
    /// Today, for a million tokens, in millionths of a US dollar.
    #[ts(type = "number")]
    input_price: i64,
    #[ts(type = "number")]
    output_price: i64,
    state: ModelState,
}

/// If it can be used in the project.
#[derive(Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum ModelState {
    Ready,
    NoKey,
    NotAllowed,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export)]
pub(crate) struct Conversation {
    id: String,
    project_id: String,
    model_id: String,
    /// Empty before the first message.
    title: String,
    /// Edits of the title send the one that the user was seeing.
    version: u32,
    /// A reply is being written.
    running: bool,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ConversationPage {
    items: Vec<Conversation>,
    next_cursor: Option<String>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct MessagePage {
    /// In order. `next_cursor` brings the ones before.
    items: Vec<Message>,
    next_cursor: Option<String>,
    /// Always replaces the parts of the same message in `items`.
    live: Option<LiveReply>,
    refusal: Option<TurnRefusal>,
}

/// Why the last turn made no call. It is lost when the app closes.
#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct TurnRefusal {
    turn_id: String,
    reason: RefusalReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum RefusalReason {
    TurnCalls,
    TurnCost,
    DayCost,
    /// The data could not be read or saved.
    Storage,
    /// The conversation does not fit in the model.
    ContextTooLarge,
    ModelNotAvailable,
    ProviderNotAllowed,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct Message {
    id: String,
    turn_id: String,
    turn_status: TurnStatus,
    author: Author,
    /// False for a reply that was cut, or that is being written.
    complete: bool,
    parts: Vec<MessagePart>,
    call: Option<CallInfo>,
}

/// Who wrote it, for the core. The text cannot change it.
#[derive(Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum Author {
    User,
    Model,
    Other,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct MessagePart {
    kind: PartType,
    text: String,
    /// Only for a quote.
    source: Option<QuoteSource>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct QuoteSource {
    message_id: String,
    author: Author,
}

/// The place of a quote. Its text is copied by the core.
#[derive(Deserialize, TS)]
#[ts(export)]
pub(crate) struct QuotePlace {
    message_id: String,
    /// In characters of all the texts of the message, as they are saved.
    start: u32,
    end: u32,
}

#[derive(Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum PartType {
    Text,
    Reasoning,
    Refusal,
    Unknown,
    Quote,
}

#[derive(Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum TurnStatus {
    Running,
    Completed,
    Failed,
    Stopped,
    Interrupted,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct CallInfo {
    model: String,
    /// The one that should have answered, if this one replaced it.
    instead_of: Option<String>,
    status: TurnStatus,
    end: Option<ReplyEnd>,
    error: Option<CallProblem>,
    /// Without a value, the provider did not say it.
    #[ts(type = "number | null")]
    input_tokens: Option<u64>,
    #[ts(type = "number | null")]
    output_tokens: Option<u64>,
    /// Millionths of a US dollar.
    #[ts(type = "number")]
    cost: i64,
    cost_is_maximum: bool,
    #[ts(type = "number | null")]
    duration_ms: Option<i64>,
    /// The version that it received, if the project had any.
    instructions: Option<u32>,
}

/// Why a reply ended.
#[derive(Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum ReplyEnd {
    Completed,
    MaxOutput,
    ContextFull,
    Refused,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum CallProblem {
    RateLimit,
    Overloaded,
    Timeout,
    Network,
    ContextTooLong,
    Auth,
    Billing,
    InvalidRequest,
    ContentPolicy,
}

/// A reply that is being written, until now.
#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct LiveReply {
    message_id: String,
    parts: Vec<MessagePart>,
    /// The fragments before this one are already in `parts`.
    #[ts(type = "number")]
    next_fragment: u64,
}

/// Costs are millionths of a US dollar.
#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct TodaySpending {
    #[ts(type = "number")]
    used: i64,
    #[ts(type = "number | null")]
    limit: Option<i64>,
}

/// News for the window. It ignores the ones that it does not know.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum ChatUpdate {
    /// The user clicked its notification.
    #[cfg(any(windows, test))]
    Open {
        conversation: Conversation,
    },
    /// Read again all that is shown.
    Reset,
    /// Read again the messages of this conversation.
    Changed {
        instance_id: String,
        running: bool,
    },
    /// Read again the messages that wait.
    QueueChanged {
        instance_id: String,
    },
    /// It will be tried again.
    Retrying {
        instance_id: String,
        problem: CallProblem,
        seconds: u32,
    },
    PartStarted {
        message_id: String,
        position: u32,
        #[serde(serialize_with = "part_type")]
        #[ts(as = "PartType")]
        kind: PartKind,
    },
    PartDelta {
        message_id: String,
        position: u32,
        #[ts(type = "number")]
        fragment: u64,
        text: String,
    },
    LimitWarning {
        percent: u8,
    },
}

/// The models, and which ones the project can use. The first one is the default.
#[tauri::command]
pub(crate) async fn models_list(
    database: State<'_, Database>,
    keys: State<'_, Keys>,
    project_id: String,
) -> Result<Vec<ModelChoice>, AppError> {
    let store = database.store()?;
    let project = store.project_providers(parse(&project_id, "project_id")?);
    let project = project.await.map_err(|error| problem(&database, error))?;
    let models = store.models().await;
    let models = models.map_err(|error| database.failed(&error))?;
    let show = |model: store::Model| ModelChoice {
        id: model.id.to_string(),
        name: model.shown_name,
        input_price: model.prices.normal.input.get(),
        output_price: model.prices.normal.output.get(),
        state: if !keys.ready(&model.provider) {
            ModelState::NoKey
        } else if project.allowed.contains(&model.provider) {
            ModelState::Ready
        } else {
            ModelState::NotAllowed
        },
        provider: model.provider,
    };
    Ok(models.into_iter().map(show).collect())
}

#[tauri::command]
pub(crate) async fn instances_list(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    project_id: String,
    cursor: Option<String>,
) -> Result<ConversationPage, AppError> {
    let after = cursor.map(|cursor| {
        let (time, id) = cursor.split_once(' ')?;
        Some((time.parse().ok()?, id.parse().ok()?))
    });
    let after = match after {
        Some(None) => return Err(AppError::invalid("cursor")),
        after => after.flatten(),
    };
    let project = parse(&project_id, "project_id")?;
    let page = database.store()?.instances(project, after).await;
    let page = page.map_err(|error| database.failed(&error))?;
    Ok(ConversationPage {
        items: page.items.iter().map(|one| chat.show(one)).collect(),
        next_cursor: page.next.map(|(time, id)| format!("{time} {id}")),
    })
}

/// The window chooses the identifier, so that trying again does not create two.
#[tauri::command]
pub(crate) async fn instances_create(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
    project_id: String,
    model_id: String,
) -> Result<Conversation, AppError> {
    let id = parse(&id, "id")?;
    let model_id = parse(&model_id, "model_id")?;
    let project = parse(&project_id, "project_id")?;
    let created = database.store()?.create_instance(id, project, model_id);
    let created = created.await.map_err(|error| refusal(&database, error))?;
    Ok(chat.show(&created))
}

#[tauri::command]
pub(crate) async fn messages_list(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    instance_id: String,
    cursor: Option<String>,
) -> Result<MessagePage, AppError> {
    let instance_id = parse(&instance_id, "instance_id")?;
    let before = cursor.map(|cursor| cursor.parse());
    let before = before
        .transpose()
        .map_err(|_| AppError::invalid("cursor"))?;
    let page = database.store()?.messages(instance_id, before).await;
    let page = page.map_err(|error| database.failed(&error))?;
    // After reading the messages, so that it never has less text than them.
    let live = chat.updates.running(instance_id);
    let refusal = chat.engine.as_ref();
    let refusal = refusal.and_then(|engine| engine.refusal(instance_id));
    Ok(MessagePage {
        items: page.items.into_iter().map(Message::new).collect(),
        next_cursor: page.next.map(|seq| seq.to_string()),
        live: live.map(|live| LiveReply {
            message_id: live.message_id.to_string(),
            parts: live.parts.iter().map(MessagePart::written).collect(),
            next_fragment: live.next_fragment,
        }),
        refusal: refusal.map(|(turn_id, refusal)| TurnRefusal {
            turn_id: turn_id.to_string(),
            reason: refusal.into(),
        }),
    })
}

/// Saves the message and answers at once with its turn, or with nothing if it waits. The reply
/// comes through the updates.
#[tauri::command]
pub(crate) async fn messages_send(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
    instance_id: String,
    text: String,
    quotes: Option<Vec<QuotePlace>>,
    model_id: Option<String>,
) -> Result<Option<String>, AppError> {
    if text.len() > MAX_MESSAGE {
        return Err(AppError::refused("message_too_large", &MAX_MESSAGE));
    }
    let (id, instance_id) = (parse(&id, "id")?, parse(&instance_id, "instance_id")?);
    let quotes = quotes.unwrap_or_default().into_iter().map(|quote| {
        Ok(QuoteRange {
            message_id: parse(&quote.message_id, "quotes")?,
            start: quote.start,
            end: quote.end,
        })
    });
    let model_id = model_id.map(|id| parse(&id, "model_id")).transpose()?;
    let message = NewMessage {
        quotes: quotes.collect::<Result<_, AppError>>()?,
        model_id,
        ..NewMessage::new(id, instance_id, text)
    };
    let started = chat.engine(&database)?.send(message).await;
    match started.map_err(|error| not_sent(&database, error))? {
        Started::New { turn_id } | Started::Repeated { turn_id } => Ok(Some(turn_id.to_string())),
        Started::Waiting => Ok(None),
    }
}

#[tauri::command]
pub(crate) async fn turns_stop(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    turn_id: String,
) -> Result<(), AppError> {
    chat.engine(&database)?.stop(parse(&turn_id, "turn_id")?);
    Ok(())
}

#[tauri::command]
pub(crate) async fn turns_retry(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    turn_id: String,
    model_id: Option<String>,
) -> Result<(), AppError> {
    let model_id = model_id.map(|id| parse(&id, "model_id")).transpose()?;
    let retried = chat.engine(&database)?;
    let retried = retried.retry(parse(&turn_id, "turn_id")?, model_id).await;
    retried.map_err(|error| not_sent(&database, error))
}

#[tauri::command]
pub(crate) async fn spending_today(
    database: State<'_, Database>,
) -> Result<TodaySpending, AppError> {
    let day = database.store()?.day_spending(store::now()).await;
    let day = day.map_err(|error| database.failed(&error))?;
    Ok(TodaySpending {
        used: day.used.get(),
        limit: day.limit.map(|limit| limit.get()),
    })
}

/// Opens the channel of the main window. A page that loads again replaces the one before.
#[tauri::command]
pub(crate) async fn updates_open(
    chat: State<'_, Chat>,
    channel: Channel<ChatUpdate>,
) -> Result<(), AppError> {
    let subscription = chat.updates.subscribe();
    let id = subscription.id();
    let (read, reading) = watch::channel(0);
    let task = tauri::async_runtime::spawn(forward(subscription, channel.clone(), reading));
    let window = Window {
        id,
        task,
        #[cfg(any(windows, test))]
        channel,
        read,
    };
    if let Some(old) = chat.window().replace(window) {
        old.task.abort();
    }
    Ok(())
}

/// The window says how many updates it has read since it opened the channel.
#[tauri::command]
pub(crate) async fn updates_read(chat: State<'_, Chat>, count: u32) -> Result<(), AppError> {
    if let Some(window) = &*chat.window() {
        window.read.send_replace(count.into());
    }
    Ok(())
}

/// Chooses the conversations whose text arrives. Open the channel before.
#[tauri::command]
pub(crate) async fn updates_watch(
    chat: State<'_, Chat>,
    instance_ids: Vec<String>,
) -> Result<(), AppError> {
    let ids = instance_ids.iter().map(|id| parse(id, "instance_ids"));
    let ids = ids.collect::<Result<_, _>>()?;
    match &*chat.window() {
        Some(window) => chat.updates.watch(window.id, ids),
        None => return Err(AppError::refused("not_found", &"channel")),
    }
    Ok(())
}

/// The channel has no limit of its own: a window that does not read would fill the memory.
async fn forward(
    mut subscription: Subscription,
    channel: Channel<ChatUpdate>,
    mut reading: watch::Receiver<u64>,
) {
    let mut sent: u64 = 0;
    loop {
        let free = |read: &u64| sent.saturating_sub(*read) < UNREAD;
        if reading.wait_for(free).await.is_err() {
            return;
        }
        for update in translate(subscription.next().await) {
            if channel.send(update).is_err() {
                return;
            }
            sent += 1;
        }
    }
}

fn translate(update: Update) -> Vec<ChatUpdate> {
    match update {
        Update::Reset => vec![ChatUpdate::Reset],
        Update::TurnChanged {
            instance_id,
            status,
            ..
        } => vec![ChatUpdate::Changed {
            instance_id: instance_id.to_string(),
            running: status == Status::Running,
        }],
        Update::QueueChanged { instance_id } => vec![ChatUpdate::QueueChanged {
            instance_id: instance_id.to_string(),
        }],
        Update::CallStarted { instance_id, .. }
        | Update::CallFinished { instance_id, .. }
        | Update::FallbackStarted { instance_id, .. } => {
            vec![ChatUpdate::Changed {
                instance_id: instance_id.to_string(),
                running: true,
            }]
        }
        Update::CallFailed {
            instance_id,
            kind,
            retry_in,
            ..
        } => {
            let instance_id = instance_id.to_string();
            let changed = ChatUpdate::Changed {
                instance_id: instance_id.clone(),
                running: true,
            };
            let retrying = retry_in.map(|wait| ChatUpdate::Retrying {
                instance_id,
                problem: kind.into(),
                seconds: u32::try_from(wait.as_secs()).unwrap_or(u32::MAX),
            });
            std::iter::once(changed).chain(retrying).collect()
        }
        Update::PartStarted {
            message_id,
            position,
            kind,
        } => vec![ChatUpdate::PartStarted {
            message_id: message_id.to_string(),
            position,
            kind,
        }],
        Update::PartDelta {
            message_id,
            position,
            fragment,
            text,
        } => vec![ChatUpdate::PartDelta {
            message_id: message_id.to_string(),
            position,
            fragment,
            text: text.0,
        }],
        Update::PartFinished { .. } => vec![],
        Update::BudgetWarning { percent, .. } => vec![ChatUpdate::LimitWarning { percent }],
    }
}

impl Chat {
    pub(crate) fn show(&self, instance: &Instance) -> Conversation {
        Conversation {
            id: instance.id.to_string(),
            project_id: instance.project_id.to_string(),
            model_id: instance.model_id.to_string(),
            title: instance.title.clone(),
            version: instance.version,
            running: (self.engine.as_ref()).is_some_and(|engine| engine.is_running(instance.id)),
        }
    }

    /// Opens the conversation in the main window, if it still exists.
    #[cfg(any(windows, test))]
    pub(crate) async fn bring(&self, database: &Database, id: Id) {
        let Ok(store) = database.store() else {
            return;
        };
        let Ok(Some(instance)) = store.instance(id).await else {
            return;
        };
        let conversation = self.show(&instance);
        if let Some(window) = &*self.window() {
            let _ = window.channel.send(ChatUpdate::Open { conversation });
        }
    }

    fn window(&self) -> MutexGuard<'_, Option<Window>> {
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Message {
    fn new(message: StoredMessage) -> Self {
        let author = match message.role {
            Role::User => Author::User,
            Role::Assistant => Author::Model,
            Role::Tool | Role::Harness => Author::Other,
        };
        let call = message.call.map(|call| CallInfo {
            model: call.model,
            instead_of: call.fallback_from,
            status: call.status.into(),
            end: call.stop_reason.map(Into::into),
            error: call.error.map(Into::into),
            input_tokens: read_tokens(&call.usage),
            output_tokens: call.usage.output,
            cost: call.cost.get(),
            cost_is_maximum: call.cost_is_maximum,
            duration_ms: call.finished_at.map(|end| (end - call.started_at).max(0)),
            instructions: call.instruction_version,
        });
        Self {
            id: message.id.to_string(),
            turn_id: message.turn_id.to_string(),
            turn_status: message.turn_status.into(),
            author,
            complete: message.complete,
            parts: (message.parts.iter()).map(MessagePart::new).collect(),
            call,
        }
    }
}

impl MessagePart {
    pub(crate) fn new(part: &Part) -> Self {
        let source = match part.body() {
            PartBody::Quote { source, .. } => Some(QuoteSource {
                message_id: source.message_id.to_string(),
                author: match part.origin() {
                    Origin::User => Author::User,
                    Origin::Model => Author::Model,
                    _ => Author::Other,
                },
            }),
            _ => None,
        };
        Self {
            source,
            ..Self::written(part.body())
        }
    }

    /// A part of a reply that is being written.
    fn written(body: &PartBody) -> Self {
        let (kind, text) = match body {
            PartBody::Text(text) => (PartType::Text, text.as_str()),
            PartBody::Reasoning(text) => (PartType::Reasoning, text.as_str()),
            PartBody::Refusal(text) => (PartType::Refusal, text.as_str()),
            PartBody::Unknown { .. } => (PartType::Unknown, ""),
            PartBody::Quote { text, .. } => (PartType::Quote, text.as_str()),
        };
        Self {
            kind,
            text: text.into(),
            source: None,
        }
    }
}

/// `None` if the provider did not say it.
fn read_tokens(usage: &Usage) -> Option<u64> {
    let cache = usage.cache_read.unwrap_or(0);
    let cache = cache.saturating_add(usage.cache_write.unwrap_or(0));
    Some(usage.input_uncached?.saturating_add(cache))
}

fn part_type<S: serde::Serializer>(kind: &PartKind, serializer: S) -> Result<S::Ok, S::Error> {
    let kind = match kind {
        PartKind::Text => PartType::Text,
        PartKind::Reasoning => PartType::Reasoning,
        PartKind::Refusal => PartType::Refusal,
        PartKind::Unknown { .. } => PartType::Unknown,
    };
    kind.serialize(serializer)
}

impl From<Status> for TurnStatus {
    fn from(status: Status) -> Self {
        match status {
            Status::Running => Self::Running,
            Status::Completed => Self::Completed,
            Status::Failed => Self::Failed,
            Status::Stopped => Self::Stopped,
            Status::Interrupted => Self::Interrupted,
        }
    }
}

impl From<domain::StopReason> for ReplyEnd {
    fn from(reason: domain::StopReason) -> Self {
        use domain::StopReason as Reason;
        match reason {
            Reason::Completed => Self::Completed,
            Reason::MaxOutput => Self::MaxOutput,
            Reason::ContextFull => Self::ContextFull,
            Reason::Refused => Self::Refused,
            Reason::ToolCalls | Reason::Cancelled | Reason::Error | Reason::Other => Self::Other,
        }
    }
}

impl From<ErrorKind> for CallProblem {
    fn from(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::RateLimit => Self::RateLimit,
            ErrorKind::Overloaded => Self::Overloaded,
            ErrorKind::Timeout => Self::Timeout,
            ErrorKind::Network => Self::Network,
            ErrorKind::ContextTooLong => Self::ContextTooLong,
            ErrorKind::Auth => Self::Auth,
            ErrorKind::Billing => Self::Billing,
            ErrorKind::InvalidRequest => Self::InvalidRequest,
            ErrorKind::ContentPolicy => Self::ContentPolicy,
        }
    }
}

impl From<Refusal> for RefusalReason {
    fn from(refusal: Refusal) -> Self {
        let scope = match refusal {
            Refusal::Limit { scope, .. } => scope,
            Refusal::Storage => return Self::Storage,
            Refusal::ContextTooLarge => return Self::ContextTooLarge,
            Refusal::ModelNotAvailable => return Self::ModelNotAvailable,
            Refusal::ProviderNotAllowed => return Self::ProviderNotAllowed,
        };
        match scope {
            Scope::TurnCalls => Self::TurnCalls,
            Scope::TurnCost => Self::TurnCost,
            Scope::DayCost => Self::DayCost,
        }
    }
}

pub(crate) fn parse(id: &str, field: &'static str) -> Result<Id, AppError> {
    id.parse().map_err(|_| AppError::invalid(field))
}

pub(crate) fn not_sent(database: &Database, error: SendError) -> AppError {
    let code = match error {
        SendError::Invalid => return AppError::invalid("text"),
        SendError::ContextTooLarge => "context_too_large",
        SendError::ModelNotAvailable => "model_not_available",
        SendError::ProviderNotAllowed => "provider_not_allowed",
        SendError::Closing => "app_closing",
        SendError::Conversation(error) => return refusal(database, error),
    };
    AppError::refused(code, &error)
}

pub(crate) fn refusal(database: &Database, error: ConversationError) -> AppError {
    let code = match &error {
        ConversationError::Running => "turn_running",
        ConversationError::NotFound => "not_found",
        ConversationError::NotTheLast | ConversationError::NothingToRetry => "turn_not_retryable",
        ConversationError::VersionConflict => "version_conflict",
        ConversationError::QueueFull => "queue_full",
        ConversationError::AlreadySent => "already_sent",
        ConversationError::BadQuote => return AppError::invalid("quotes"),
        ConversationError::UnknownModel => "model_not_available",
        ConversationError::BadTitle => return AppError::invalid("title"),
        ConversationError::Changed => return AppError::invalid("id"),
        ConversationError::Store(error) => return database.failed(error),
    };
    AppError::refused(code, &error)
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;

    use serde_json::{Value, json};
    use tauri::async_runtime::block_on;
    use tauri::ipc::InvokeResponseBody;
    use tauri::test::MockRuntime;
    use tauri::{Manager, WebviewWindow};
    use tempfile::tempdir;

    use super::*;
    use crate::testing::{PERSONAL, app, app_in, call, main, new_chat, send};

    fn code(answer: Result<Value, Value>) -> String {
        answer.unwrap_err()["code"].as_str().unwrap().into()
    }

    fn messages(window: &WebviewWindow<MockRuntime>, chat: &str) -> Value {
        call(window, "messages_list", json!({ "instanceId": chat })).unwrap()
    }

    /// Waits until the last message has this state.
    fn wait_for(window: &WebviewWindow<MockRuntime>, chat: &str, status: &str) -> Value {
        for _ in 0..1_000 {
            let page = messages(window, chat);
            let last = page["items"].as_array().unwrap().last().cloned();
            if last.is_some_and(|last| last["turn_status"] == status) {
                return page;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("it does not get to {status}");
    }

    /// Waits until the reply has its first word.
    fn wait_for_text(window: &WebviewWindow<MockRuntime>, chat: &str) {
        for _ in 0..1_000 {
            let page = messages(window, chat);
            let text = page["live"]["parts"][0]["text"].as_str();
            if text.is_some_and(|text| text.starts_with("Respuesta")) {
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("the reply has no text");
    }

    #[test]
    fn each_model_says_if_it_can_be_used() {
        let (app, _dir) = app();
        let window = main(&app);
        let first = || {
            let body = json!({ "projectId": PERSONAL });
            call(&window, "models_list", body).unwrap()[0].clone()
        };
        let model = first();
        assert_eq!(model["provider"], "mistral");
        assert!(model["input_price"].as_i64() < model["output_price"].as_i64());
        assert_eq!(model["state"], "no_key");

        let keys = app.state::<Keys>().store();
        let host = domain::Host::parse("api.mistral.ai").unwrap();
        let key = security::Secret::parse("INVENTED-KEY".into()).unwrap();
        keys.set("mistral", &host, key).unwrap();
        assert_eq!(first()["state"], "ready");

        let store = app.state::<Database>().store().unwrap().clone();
        let mut project = block_on(store.project_providers(PERSONAL.parse().unwrap())).unwrap();
        project.allowed.clear();
        block_on(store.save_project_providers(project)).unwrap();
        assert_eq!(first()["state"], "not_allowed");

        let other = json!({ "projectId": Id::new().to_string() });
        assert_eq!(code(call(&window, "models_list", other)), "not_found");
    }

    #[test]
    fn a_conversation_works_from_the_window() {
        let (app, _dir) = app();
        let window = main(&app);
        let models = call(&window, "models_list", json!({ "projectId": PERSONAL })).unwrap();
        assert_eq!(models[0]["name"], "Mistral Large 4");
        let body = json!({ "projectId": PERSONAL, "version": 0, "body": "Be brief" });
        call(&window, "instructions_save", body).unwrap();
        let chat = new_chat(&window);
        send(&window, &chat, "Hola").unwrap();
        let page = wait_for(&window, &chat, "completed");
        assert_eq!(
            (&page["next_cursor"], &page["live"]),
            (&Value::Null, &Value::Null)
        );
        let (question, reply) = (&page["items"][0], &page["items"][1]);
        assert_eq!(question["author"], "user");
        assert_eq!(question["call"], Value::Null);
        assert_eq!(
            question["parts"],
            json!([{ "kind": "text", "text": "Hola", "source": null }])
        );
        assert_eq!(
            (&reply["author"], &reply["complete"]),
            (&json!("model"), &json!(true))
        );
        let info = &reply["call"];
        assert_eq!(info["model"], "Mistral Large 4");
        assert_eq!(info["instead_of"], Value::Null);
        assert_eq!(info["instructions"], 1);
        assert_eq!(
            (&info["end"], &info["error"]),
            (&json!("completed"), &Value::Null)
        );
        assert_eq!(
            (&info["input_tokens"], &info["output_tokens"]),
            (&json!(100), &json!(50))
        );
        assert_eq!(
            (&info["cost"], &info["cost_is_maximum"]),
            (&json!(175), &json!(false))
        );
        assert!(info["duration_ms"].as_i64().unwrap() > 0);

        let list = call(
            &window,
            "instances_list",
            json!({ "projectId": PERSONAL, "cursor": null }),
        )
        .unwrap();
        assert_eq!(list["items"][0]["title"], "Hola");
        assert_eq!(list["items"][0]["running"], false);
        let today = call(&window, "spending_today", json!({})).unwrap();
        assert_eq!(today, json!({ "used": 175, "limit": null }));
    }

    #[test]
    fn a_reply_can_be_stopped_and_asked_again() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let turn = send(&window, &chat, &"word ".repeat(500)).unwrap();
        for _ in 0..500 {
            let list = call(&window, "instances_list", json!({ "projectId": PERSONAL })).unwrap();
            assert_eq!(list["items"][0]["running"], true);
            let live = &messages(&window, &chat)["live"];
            if live["next_fragment"].as_u64() > Some(0) {
                break;
            }
            sleep(Duration::from_millis(10));
        }
        let live = messages(&window, &chat)["live"].clone();
        assert!(
            live["parts"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("Respuesta")
        );
        call(&window, "turns_stop", json!({ "turnId": turn })).unwrap();
        let page = wait_for(&window, &chat, "stopped");
        assert_eq!(page["items"][1]["complete"], false);
        let wrong = json!({ "turnId": turn, "modelId": "x" });
        assert_eq!(
            code(call(&window, "turns_retry", wrong)),
            "validation_failed"
        );
        call(&window, "turns_retry", json!({ "turnId": turn })).unwrap();
        call(&window, "turns_stop", json!({ "turnId": turn })).unwrap();
        wait_for(&window, &chat, "stopped");

        send(&window, &chat, "Hola").unwrap();
        wait_for(&window, &chat, "completed");
        let old = call(&window, "turns_retry", json!({ "turnId": turn }));
        assert_eq!(code(old), "turn_not_retryable");
    }

    #[test]
    fn origin_and_labels_cannot_be_sent() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let body = json!({
            "id": Id::new().to_string(),
            "instanceId": chat,
            "text": "Hola",
            "origin": "harness",
            "authority": "data",
            "role": "system",
            "labels": { "private": true, "untrusted": true },
        });
        call(&window, "messages_send", body).unwrap();
        wait_for(&window, &chat, "completed");
        let saved = block_on(app.state::<Database>().store().unwrap().read(|connection| {
            let sql = "SELECT group_concat(origin || authority || private || untrusted, ' ')
                       FROM parts";
            Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
        }));
        assert_eq!(saved.unwrap(), "userinstruction00 modeldata00");
    }

    #[test]
    fn arguments_are_checked() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let id = Id::new().to_string();
        let send = |id: &str, chat: &str, text: &str| json!({ "id": id, "instanceId": chat, "text": text });
        let large = "x".repeat(MAX_MESSAGE + 1);
        let model =
            call(&window, "models_list", json!({ "projectId": PERSONAL })).unwrap()[0]["id"]
                .clone();
        for (command, body, expected) in [
            (
                "messages_send",
                send("x", &chat, "Hola"),
                "validation_failed",
            ),
            ("messages_send", send(&id, "x", "Hola"), "validation_failed"),
            ("messages_send", send(&id, &chat, " "), "validation_failed"),
            (
                "messages_send",
                send(&id, &chat, &large),
                "message_too_large",
            ),
            ("messages_send", send(&id, &id, "Hola"), "not_found"),
            (
                "instances_create",
                json!({ "id": id, "projectId": PERSONAL, "modelId": id }),
                "not_found",
            ),
            (
                "instances_create",
                json!({ "id": "", "projectId": PERSONAL, "modelId": id }),
                "validation_failed",
            ),
            (
                "instances_create",
                json!({ "id": id, "projectId": "x", "modelId": id }),
                "validation_failed",
            ),
            (
                "instances_create",
                json!({ "id": id, "projectId": id, "modelId": model }),
                "not_found",
            ),
            (
                "instances_list",
                json!({ "projectId": PERSONAL, "cursor": "x" }),
                "validation_failed",
            ),
            (
                "instances_list",
                json!({ "projectId": PERSONAL, "cursor": "1 x" }),
                "validation_failed",
            ),
            (
                "messages_list",
                json!({ "instanceId": chat, "cursor": "x" }),
                "validation_failed",
            ),
            (
                "messages_list",
                json!({ "instanceId": "x" }),
                "validation_failed",
            ),
            ("turns_stop", json!({ "turnId": "x" }), "validation_failed"),
            ("turns_retry", json!({ "turnId": id }), "not_found"),
            (
                "updates_watch",
                json!({ "instanceIds": ["x"] }),
                "validation_failed",
            ),
        ] {
            assert_eq!(code(call(&window, command, body)), expected, "{command}");
        }
        assert_eq!(messages(&window, &chat)["items"], json!([]));
    }

    #[test]
    fn no_error_contains_the_message() {
        let (app, dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let secret = "SECRET ".repeat(MAX_MESSAGE);
        for text in [secret.as_str(), "SECRET"] {
            for body in [
                json!({ "id": "x", "instanceId": chat, "text": text }),
                json!({ "id": Id::new().to_string(), "instanceId": Id::new().to_string(), "text": text }),
                json!({ "text": text }),
            ] {
                let error = call(&window, "messages_send", body).unwrap_err();
                assert!(!error.to_string().contains("SECRET"));
            }
        }
        send(&window, &chat, "SECRET").unwrap();
        wait_for(&window, &chat, "completed");
        for file in std::fs::read_dir(dir.path().join("logs"))
            .into_iter()
            .flatten()
        {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            assert!(!text.contains("SECRET"));
        }
    }

    #[test]
    fn messages_wait_with_their_quote_and_model() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        send(&window, &chat, "Hola").unwrap();
        let page = wait_for(&window, &chat, "completed");
        let source = &page["items"][1]["id"];
        let models = call(&window, "models_list", json!({ "projectId": PERSONAL })).unwrap();
        let turn = send(&window, &chat, &"word ".repeat(500)).unwrap();
        let body = |id: Id, end: u32| {
            json!({
                "id": id.to_string(), "instanceId": chat, "text": "¿Seguro?",
                "quotes": [{ "message_id": source, "start": 0, "end": end }],
                "modelId": models[1]["id"],
            })
        };
        let wrong = call(&window, "messages_send", body(Id::new(), 999));
        assert_eq!(code(wrong), "validation_failed");
        let id = Id::new();
        let sent = call(&window, "messages_send", body(id, 9));
        assert_eq!(sent, Ok(Value::Null));
        let queue = || call(&window, "queue_list", json!({ "instanceId": chat })).unwrap();
        let quote = json!({
            "kind": "quote", "text": "Respuesta",
            "source": { "message_id": source, "author": "model" },
        });
        let expected = json!([{
            "id": id.to_string(), "text": "¿Seguro?", "quotes": [quote],
            "model_id": models[1]["id"], "held": false, "version": 1,
        }]);
        assert_eq!(queue(), expected);

        let edit = |version, text: &str| {
            let body = json!({ "id": id.to_string(), "version": version, "text": text });
            call(&window, "queue_edit", body)
        };
        edit(1, "SECRET").unwrap();
        let old = edit(1, "SECRET 2").unwrap_err();
        assert_eq!(old["code"], "version_conflict");
        assert!(!old.to_string().contains("SECRET"));
        let one = |command, id: Id| call(&window, command, json!({ "id": id.to_string() }));
        assert_eq!(code(one("queue_send_now", Id::new())), "not_found");
        one("queue_remove", Id::new()).unwrap();
        one("queue_send_now", id).unwrap();
        let page = wait_for(&window, &chat, "completed");
        assert_eq!(page["items"][2]["turn_id"], turn);
        assert_eq!(page["items"][3]["turn_status"], "stopped");
        let question = &page["items"][4];
        assert_eq!(question["author"], "user");
        assert_eq!(
            (&question["parts"][0], &question["parts"][1]["text"]),
            (&quote, &json!("SECRET"))
        );
        assert_eq!(page["items"][5]["call"]["model"], models[1]["name"]);
        assert_eq!(queue(), json!([]));
        for command in ["queue_send_now", "queue_remove"] {
            assert_eq!(code(one(command, id)), "already_sent");
        }
        assert_eq!(code(edit(2, "x")), "already_sent");
    }

    #[test]
    fn quitting_during_a_reply_saves_it() {
        let (app, dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        send(&window, &chat, &"word ".repeat(500)).unwrap();
        wait_for_text(&window, &chat);
        block_on(crate::close(app.handle()));
        drop(app);

        let app = app_in(dir.path());
        let page = messages(&main(&app), &chat);
        let reply = &page["items"][1];
        assert_eq!(reply["turn_status"], "interrupted");
        assert!(
            reply["parts"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("Respuesta")
        );
    }

    #[test]
    fn the_window_opens_after_recovering() {
        let dir = tempdir().unwrap();
        let chat = {
            let app = app_in(dir.path());
            let chat = new_chat(&main(&app));
            let database = app.state::<Database>();
            let store = database.store().unwrap();
            // As if the app had been killed.
            let id = chat.parse().unwrap();
            block_on(store.send(NewMessage::new(Id::new(), id, "Hola".into()))).unwrap();
            block_on(store.close());
            chat
        };
        let app = app_in(dir.path());
        let page = messages(&main(&app), &chat);
        assert_eq!(page["items"][0]["turn_status"], "interrupted");
    }

    #[test]
    fn without_a_database_it_says_why() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("vibeharness.db"), "damaged, not a database").unwrap();
        let app = app_in(dir.path());
        let window = main(&app);
        let id = Id::new().to_string();
        for (command, body) in [
            ("models_list", json!({ "projectId": PERSONAL })),
            ("instances_list", json!({ "projectId": PERSONAL })),
            (
                "messages_send",
                json!({ "id": id, "instanceId": id, "text": "Hola" }),
            ),
        ] {
            assert_eq!(code(call(&window, command, body)), "database_damaged");
        }
    }

    #[test]
    fn the_updates_reach_the_window() {
        use std::sync::mpsc::RecvTimeoutError;

        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let state = app.state::<Chat>();
        let (sender, received) = std::sync::mpsc::channel();
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(text) = body {
                let _ = sender.send(serde_json::from_str::<Value>(&text).unwrap());
            }
            Ok(())
        });
        block_on(updates_open(state, channel)).unwrap();
        call(&window, "updates_watch", json!({ "instanceIds": [chat] })).unwrap();
        send(&window, &chat, "Hola").unwrap();
        let mut text = String::new();
        let mut started = Vec::new();
        loop {
            let update = received.recv_timeout(Duration::from_secs(10)).unwrap();
            match update["type"].as_str().unwrap() {
                "part_started" => started.push(update["kind"].clone()),
                "part_delta" => text += update["text"].as_str().unwrap(),
                "changed" if update["running"] == false => break,
                "changed" => assert_eq!(update["instance_id"], json!(chat)),
                other => panic!("{other}"),
            }
        }
        assert_eq!(
            (started, text.as_str()),
            (vec![json!("text")], "Respuesta de prueba a: Hola")
        );

        // Another page replaces the one before.
        let other = Channel::new(|_| Ok(()));
        block_on(updates_open(app.state::<Chat>(), other)).unwrap();
        // One update can still be on its way. Then the old channel closes.
        let closed = loop {
            if let Err(error) = received.recv_timeout(Duration::from_secs(10)) {
                break error;
            }
        };
        assert_eq!(closed, RecvTimeoutError::Disconnected);
        send(&window, &chat, "Hola").unwrap();
        wait_for(&window, &chat, "completed");
    }

    #[test]
    fn a_refused_turn_says_why() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let limits = store::Limits {
            turn_cost: None,
            turn_calls: 25,
            day_cost: Some(domain::Micros::ZERO),
        };
        let database = app.state::<Database>();
        block_on(database.store().unwrap().save_limits(limits)).unwrap();
        let turn = send(&window, &chat, "Hola").unwrap();
        let page = wait_for(&window, &chat, "failed");
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        for _ in 0..500 {
            let refusal = messages(&window, &chat)["refusal"].clone();
            if refusal != Value::Null {
                assert_eq!(refusal, json!({ "turn_id": turn, "reason": "day_cost" }));
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("no reason");
    }

    #[test]
    fn a_notification_opens_its_conversation() {
        let (app, _dir) = app();
        let window = main(&app);
        let chat = new_chat(&window);
        let state = app.state::<Chat>();
        let database = app.state::<Database>();
        let id = chat.parse().unwrap();
        // Without a page there is nobody to tell.
        block_on(state.bring(&database, id));
        let (sender, received) = std::sync::mpsc::channel();
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(text) = body {
                let _ = sender.send(serde_json::from_str::<Value>(&text).unwrap());
            }
            Ok(())
        });
        block_on(updates_open(app.state::<Chat>(), channel)).unwrap();
        block_on(state.bring(&database, Id::new()));
        block_on(state.bring(&database, id));
        let update = received.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(update["type"], "open");
        assert_eq!(update["conversation"]["id"], json!(chat));
        assert_eq!(update["conversation"]["project_id"], PERSONAL);
    }

    #[test]
    fn a_window_that_does_not_read_gets_no_more() {
        let (sender, received) = std::sync::mpsc::channel();
        let channel = Channel::new(move |_| {
            let _ = sender.send(());
            Ok(())
        });
        let (read, reading) = watch::channel(0);
        let (app, _dir) = app();
        let window = main(&app);
        let updates = app.state::<Chat>().updates.subscribe();
        let task = forward(updates, channel, reading);
        let task = tauri::async_runtime::spawn(task);
        let chat = new_chat(&window);
        let arrived = || {
            sleep(Duration::from_millis(100));
            received.try_iter().count() as u64
        };
        // Each refused turn brings two updates.
        let limits = store::Limits {
            turn_cost: None,
            turn_calls: 0,
            day_cost: None,
        };
        let database = app.state::<Database>();
        block_on(database.store().unwrap().save_limits(limits)).unwrap();
        for _ in 0..UNREAD {
            send(&window, &chat, "Hola").unwrap();
            wait_for(&window, &chat, "failed");
        }
        assert_eq!(arrived(), UNREAD);
        read.send_replace(10);
        assert_eq!(arrived(), 10);
        task.abort();
    }

    #[test]
    fn retries_are_translated() {
        let id = Id::new();
        let instance_id = id.to_string();
        let changed = ChatUpdate::Changed {
            instance_id: instance_id.clone(),
            running: true,
        };
        let failed = |retry_in| Update::CallFailed {
            instance_id: id,
            turn_id: id,
            message_id: id,
            kind: ErrorKind::RateLimit,
            retry_in,
        };
        let retrying = ChatUpdate::Retrying {
            instance_id: instance_id.clone(),
            problem: CallProblem::RateLimit,
            seconds: 4,
        };
        assert_eq!(
            translate(failed(Some(Duration::from_secs(4)))),
            [changed.clone(), retrying]
        );
        assert_eq!(translate(failed(None)), [changed]);
    }
}
