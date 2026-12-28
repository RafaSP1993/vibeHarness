//! Commands of the messages that wait until the reply before them ends.

use serde::Serialize;
use store::Waiting;
use tauri::State;
use ts_rs::TS;

use crate::chat::{Chat, MessagePart, not_sent, parse};
use crate::status::{AppError, Database};

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct WaitingMessage {
    id: String,
    text: String,
    quotes: Vec<MessagePart>,
    /// If it changes the model.
    model_id: Option<String>,
    /// It is not sent until the user says it.
    held: bool,
    version: u32,
}

impl From<Waiting> for WaitingMessage {
    fn from(message: Waiting) -> Self {
        Self {
            id: message.id.to_string(),
            text: message.text,
            quotes: message.quotes.iter().map(MessagePart::new).collect(),
            model_id: message.model_id.map(|id| id.to_string()),
            held: message.held,
            version: message.version,
        }
    }
}

/// In the order in which they will be sent.
#[tauri::command]
pub(crate) async fn queue_list(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    instance_id: String,
) -> Result<Vec<WaitingMessage>, AppError> {
    let instance_id = parse(&instance_id, "instance_id")?;
    let waiting = chat.engine(&database)?.waiting(instance_id).await;
    let waiting = waiting.map_err(|error| not_sent(&database, error))?;
    Ok(waiting.into_iter().map(Into::into).collect())
}

#[tauri::command]
pub(crate) async fn queue_edit(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
    version: u32,
    text: String,
) -> Result<(), AppError> {
    let edited = chat.engine(&database)?;
    let edited = edited.edit_waiting(parse(&id, "id")?, version, &text).await;
    edited.map_err(|error| not_sent(&database, error))
}

#[tauri::command]
pub(crate) async fn queue_remove(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
) -> Result<(), AppError> {
    let removed = chat.engine(&database)?.remove_waiting(parse(&id, "id")?);
    let removed = removed.await;
    removed.map_err(|error| not_sent(&database, error))
}

/// Stops the reply, keeping its text, and sends this message.
#[tauri::command]
pub(crate) async fn queue_send_now(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
) -> Result<(), AppError> {
    let sent = chat.engine(&database)?.send_now(parse(&id, "id")?).await;
    sent.map_err(|error| not_sent(&database, error))
}
