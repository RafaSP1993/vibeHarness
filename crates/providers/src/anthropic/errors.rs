use domain::{CallError, Charged, ErrorKind};
use security::header::HeaderMap;
use serde_json::Value;

use crate::http::{failed, read_code, retry_after};

/// It comes as a 429, but waiting does not help.
const SPENT: &str = "enforced_spend_limit_reached";
/// A long input has no code, only this text.
const TOO_LONG: &str = "prompt is too long";

/// An answer that is an error: <https://platform.claude.com/docs/en/api/errors>.
pub fn from_answer(status: u16, headers: &HeaderMap, body: &[u8]) -> CallError {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let error = from_event(&body["error"]);
    let kind = match status {
        _ if error.code.as_deref() == Some(SPENT) => ErrorKind::Billing,
        401 | 403 => ErrorKind::Auth,
        402 => ErrorKind::Billing,
        413 => ErrorKind::ContextTooLong,
        400 if error.kind == ErrorKind::ContextTooLong => error.kind,
        429 => ErrorKind::RateLimit,
        500.. => ErrorKind::Overloaded,
        _ => ErrorKind::InvalidRequest,
    };
    CallError {
        kind,
        retry_after: retry_after(headers),
        charged: if status >= 500 {
            Charged::Unknown
        } else {
            Charged::No
        },
        ..error
    }
}

/// An error in the middle of a reply, which has no status. It may have cost money.
pub fn from_event(error: &Value) -> CallError {
    let code = read_code(&error["details"]["error_code"]);
    let message = error["message"].as_str().unwrap_or_default();
    let kind = match error["type"].as_str() {
        _ if code.as_deref() == Some(SPENT) => ErrorKind::Billing,
        Some("billing_error") => ErrorKind::Billing,
        Some("authentication_error" | "permission_error") => ErrorKind::Auth,
        Some("rate_limit_error") => ErrorKind::RateLimit,
        Some("request_too_large") => ErrorKind::ContextTooLong,
        Some("invalid_request_error") if message.starts_with(TOO_LONG) => ErrorKind::ContextTooLong,
        Some("invalid_request_error" | "not_found_error") => ErrorKind::InvalidRequest,
        _ => ErrorKind::Overloaded,
    };
    CallError {
        code: code.or_else(|| read_code(&error["type"])),
        ..failed(kind)
    }
}
