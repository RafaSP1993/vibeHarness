use domain::{CallError, Charged, ErrorKind};
use security::header::HeaderMap;
use serde_json::Value;

use crate::http::{read_code, retry_after};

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
    CallError {
        kind,
        code,
        retry_after: retry_after(headers),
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
