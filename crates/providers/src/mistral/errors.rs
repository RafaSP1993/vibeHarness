use std::time::Duration;

use domain::{CallError, Charged, ErrorKind};
use security::NetworkError;
use security::header::{HeaderMap, RETRY_AFTER};
use serde_json::Value;

use super::MAX_NAME;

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
        kind,
        code: None,
        retry_after: None,
        charged,
    }
}

/// An answer that is an error: <https://docs.mistral.ai/resources/error-glossary>.
pub fn from_answer(status: u16, headers: &HeaderMap, body: &[u8]) -> CallError {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let code = read_code(&body["code"]);
    let known = code.as_deref().and_then(known_kind);
    let kind = match (status, known) {
        (400..500, Some(kind)) => kind,
        (402, _) => ErrorKind::Billing,
        (401 | 403, _) => ErrorKind::Auth,
        // Waiting does not help an account without any requests.
        (429, _) if has_no_quota(headers) => ErrorKind::Billing,
        (429, _) => ErrorKind::RateLimit,
        (500.., _) => ErrorKind::Overloaded,
        _ => ErrorKind::InvalidRequest,
    };
    let seconds = headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok()?.parse().ok());
    CallError {
        kind,
        code,
        retry_after: seconds.map(Duration::from_secs),
        charged: if status >= 500 {
            Charged::Unknown
        } else {
            Charged::No
        },
    }
}

/// The codes that say more than the status.
pub fn known_kind(code: &str) -> Option<ErrorKind> {
    match code {
        "3059" => Some(ErrorKind::ContextTooLong),
        _ if code.len() == 4 && code.starts_with("23") => Some(ErrorKind::Billing),
        _ => None,
    }
}

fn has_no_quota(headers: &HeaderMap) -> bool {
    headers
        .iter()
        .any(|(name, value)| name.as_str().starts_with("x-ratelimit-limit-") && value == "0")
}

/// A code has no spaces. Anything else could be private text.
pub fn read_code(code: &Value) -> Option<String> {
    let code = code.as_str().map_or_else(|| code.to_string(), Into::into);
    let valid = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    (code.len() <= MAX_NAME && code.bytes().all(valid) && code != "null").then_some(code)
}
