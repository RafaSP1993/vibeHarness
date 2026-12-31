//! What the adapters share: the answer of a provider, its errors and its stream.

use std::collections::VecDeque;
use std::time::Duration;

use domain::{CallError, Charged, ErrorKind, Event, Replay};
use security::header::{HeaderMap, RETRY_AFTER};
use security::{NetworkError, Response};
use serde_json::Value;

use crate::{Answer, Stream};

/// The most that we keep of a name or a code of the provider, in bytes.
const MAX_NAME: usize = 64;
/// The most that we read of an error, in bytes.
const MAX_ERROR: usize = 64 * 1024;
/// The longest that we wait for it.
const ERROR_TIME: Duration = Duration::from_secs(3);

/// Turns the bytes of a reply into events, and gathers what must be sent back later.
pub trait Decode: Default + Send + 'static {
    /// Adds to `events` what these bytes say, also what comes before an error.
    fn push(&mut self, bytes: &[u8], events: &mut Vec<Event>) -> Result<(), CallError>;

    /// Whether nothing else is expected.
    fn is_done(&self) -> bool;

    /// Call it when the connection closes. A reply that did not finish is an error.
    fn end(self) -> Result<Replay, CallError>;
}

/// Says what an answer that is an error means, from its status, headers and body.
pub type Explain = fn(u16, &HeaderMap, &[u8]) -> CallError;

pub async fn receive<D: Decode>(
    mut response: Response,
    explain: Explain,
) -> Result<Box<dyn Stream>, CallError> {
    let status = response.status().as_u16();
    if status != 200 {
        let body = read_error(&mut response).await;
        return Err(explain(status, response.headers(), &body));
    }
    Ok(Box::new(Reply {
        response,
        decoder: D::default(),
        ready: VecDeque::new(),
        failed: None,
    }))
}

/// The start of the answer. If it is cut or slow, its status is enough.
async fn read_error(response: &mut Response) -> Vec<u8> {
    let mut body = Vec::new();
    let read = async {
        while let Ok(Some(chunk)) = response.chunk().await {
            body.extend(chunk);
            if body.len() >= MAX_ERROR {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(ERROR_TIME, read).await;
    body
}

struct Reply<D> {
    response: Response,
    decoder: D,
    ready: VecDeque<Event>,
    /// It is given after the events that came before.
    failed: Option<CallError>,
}

impl<D: Decode> Stream for Reply<D> {
    fn next(&mut self) -> Answer<'_, Option<Event>> {
        Box::pin(async move {
            loop {
                if let Some(event) = self.ready.pop_front() {
                    return Ok(Some(event));
                }
                if let Some(error) = &self.failed {
                    return Err(error.clone());
                }
                if self.decoder.is_done() {
                    return Ok(None);
                }
                let mut events = Vec::new();
                let result = match self.response.chunk().await {
                    Ok(Some(chunk)) => self.decoder.push(&chunk, &mut events),
                    Ok(None) => Err(from_network(NetworkError::Failed)),
                    Err(error) => Err(from_network(error)),
                };
                self.failed = result.err();
                self.ready.extend(events);
            }
        })
    }

    fn replay(self: Box<Self>) -> Result<Replay, CallError> {
        self.decoder.end()
    }
}

/// A request that got no answer, or an answer that was cut.
pub fn from_network(error: NetworkError) -> CallError {
    let (kind, charged) = match error {
        NetworkError::Key(_) => (ErrorKind::Auth, Charged::No),
        NetworkError::Header => (ErrorKind::InvalidRequest, Charged::No),
        NetworkError::Blocked(_) | NetworkError::Unreachable => (ErrorKind::Network, Charged::No),
        NetworkError::Timeout => (ErrorKind::Timeout, Charged::Unknown),
        NetworkError::TooLarge | NetworkError::Failed => (ErrorKind::Network, Charged::Unknown),
    };
    CallError {
        charged,
        ..failed(kind)
    }
}

/// The reply had started, so it may cost money.
pub fn failed(kind: ErrorKind) -> CallError {
    CallError {
        kind,
        code: None,
        retry_after: None,
        charged: Charged::Unknown,
    }
}

/// The request could not even be written.
pub fn not_sent() -> CallError {
    CallError {
        charged: Charged::No,
        ..failed(ErrorKind::InvalidRequest)
    }
}

/// Only in seconds.
pub fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers.get(RETRY_AFTER)?.to_str().ok()?.parse().ok()?;
    Some(Duration::from_secs(seconds))
}

/// A code has no spaces. Anything else could be private text.
pub fn read_code(code: &Value) -> Option<String> {
    let code = code.as_str().map_or_else(|| code.to_string(), Into::into);
    let valid = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    (code.len() <= MAX_NAME && code.bytes().all(valid) && code != "null").then_some(code)
}

pub fn shorten(name: &str) -> String {
    name[..name.floor_char_boundary(MAX_NAME)].into()
}
