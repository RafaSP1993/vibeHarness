//! Turns our messages into requests of each provider, and its replies into our events.

pub mod anthropic;
pub mod gemini;
mod http;
mod lines;
pub mod mistral;
pub mod ollama;
pub mod openai;
mod parts;
mod sse;
#[cfg(test)]
mod testing;

use std::pin::Pin;
use std::sync::Arc;

use domain::{CallError, Event, Id, Replay};

/// A call to a model, for any provider.
#[derive(Clone, PartialEq, Eq)]
pub struct CallInput {
    pub call_id: Id,
    pub instance_id: Id,
    pub model: String,
    /// The instructions of the harness.
    pub policy: String,
    /// The ones of the user for the project.
    pub instructions: Option<String>,
    pub history: Vec<Sent>,
    /// The input and the reply together.
    pub context_window: u64,
    pub max_output: u32,
    /// `None` if the model has no such choice.
    pub effort: Option<String>,
}

impl CallInput {
    /// The message of the system.
    pub fn system(&self) -> String {
        system(&self.policy, self.instructions.as_deref())
    }
}

pub fn system(policy: &str, instructions: Option<&str>) -> String {
    match instructions {
        Some(text) => format!("{policy}\n\n# Instructions of the user\n\n{text}"),
        None => policy.into(),
    }
}

/// A message that goes to the model.
#[derive(Clone, PartialEq, Eq)]
pub enum Sent {
    User(String),
    /// A reply without its record, because it was cut or is from another provider.
    Reply(String),
    /// A reply as its provider wants it back.
    Replay {
        record: Vec<u8>,
        /// Whether it was written after the same system message as now.
        same_start: bool,
    },
}

pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, CallError>> + Send + 'a>>;

/// A service that has models.
pub trait Provider: Send + Sync {
    /// Its name in the database.
    fn id(&self) -> &'static str;

    /// The format of the replay records that it accepts.
    fn format(&self) -> &'static str;

    /// Starts one call. It never tries again by itself.
    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>>;
}

/// The ones that the app can call.
#[derive(Clone)]
pub struct Providers(Arc<[Arc<dyn Provider>]>);

impl Providers {
    pub fn new(list: Vec<Arc<dyn Provider>>) -> Self {
        Self(list.into())
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Provider>> {
        self.0.iter().find(|provider| provider.id() == id).cloned()
    }
}

/// A reply that is being written. Dropping it closes the connection.
pub trait Stream: Send {
    /// The next event, or `None` at the end. Dropping this future loses nothing.
    fn next(&mut self) -> Answer<'_, Option<Event>>;

    /// What must be sent back later. An error if the reply did not finish.
    fn replay(self: Box<Self>) -> Result<Replay, CallError>;
}
