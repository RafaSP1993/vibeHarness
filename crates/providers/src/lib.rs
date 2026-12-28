//! Turns our messages into requests of each provider, and its replies into our events.

pub mod mistral;
mod sse;

use std::pin::Pin;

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
    pub max_output: u32,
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
    Replay(Vec<u8>),
}

pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, CallError>> + Send + 'a>>;

/// A service that has models.
pub trait Provider: Send + Sync {
    /// The format of the replay records that it accepts.
    fn format(&self) -> &'static str;

    /// Starts one call. It never tries again by itself.
    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>>;
}

/// A reply that is being written. Dropping it closes the connection.
pub trait Stream: Send {
    /// The next event, or `None` at the end. Dropping this future loses nothing.
    fn next(&mut self) -> Answer<'_, Option<Event>>;

    /// What must be sent back later. An error if the reply did not finish.
    fn replay(self: Box<Self>) -> Result<Replay, CallError>;
}
