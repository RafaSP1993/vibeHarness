//! Turns our messages into requests of each provider, and its replies into our events.

pub mod mistral;
mod sse;

use domain::Id;

/// A call to a model, for any provider.
pub struct CallInput {
    pub call_id: Id,
    pub instance_id: Id,
    pub model: String,
    /// The instructions of the harness.
    pub policy: String,
    pub history: Vec<Sent>,
    pub max_output: u32,
}

/// A message that goes to the model.
pub enum Sent {
    User(String),
    /// A reply without its record, because it was cut or is from another provider.
    Reply(String),
    /// A reply as its provider wants it back.
    Replay(Vec<u8>),
}
