//! Chat Completions of Mistral: <https://docs.mistral.ai/api/endpoint/chat>.

mod decoder;
mod request;

pub use decoder::Decoder;
pub use request::{ReplayError, request_body};

/// Format of the replay records.
const FORMAT: &str = "mistral.chat.v1";
