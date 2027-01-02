use domain::{CallError, Charged, ErrorKind};
use security::header::HeaderMap;
use serde_json::Value;

use crate::http::{failed, read_code, retry_after};

/// A long input has no code of its own, and the documentation does not show its message.
const TOO_LONG: &str = "exceeds the maximum number of tokens";

/// An answer that is an error: <https://ai.google.dev/gemini-api/docs/api-errors>.
pub fn from_answer(status: u16, headers: &HeaderMap, body: &[u8]) -> CallError {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let (code, known) = read(&body["error"]);
    let kind = match (status, known) {
        (400..500, Some(kind)) => kind,
        (401 | 403, _) => ErrorKind::Auth,
        (402, _) => ErrorKind::Billing,
        (413, _) => ErrorKind::ContextTooLong,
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

/// An error in the middle of a reply, which has no status. It may have cost money.
pub fn from_event(error: &Value) -> CallError {
    let (code, known) = read(error);
    CallError {
        code,
        ..failed(known.unwrap_or(ErrorKind::Overloaded))
    }
}

fn read(error: &Value) -> (Option<String>, Option<ErrorKind>) {
    let code = read_code(&error["code"]);
    let message = error["message"].as_str().unwrap_or_default();
    let known = match code.as_deref() {
        Some("invalid_request") if message.contains(TOO_LONG) => Some(ErrorKind::ContextTooLong),
        Some("invalid_request") => Some(ErrorKind::InvalidRequest),
        Some("authentication" | "permission_denied") => Some(ErrorKind::Auth),
        // The first one is a project without billing.
        Some("failed_precondition" | "payment_required") => Some(ErrorKind::Billing),
        Some("rate_limit_exceeded" | "too_many_requests" | "quota_exceeded") => {
            Some(ErrorKind::RateLimit)
        }
        Some(
            "safety" | "recitation" | "prohibited_content" | "blocklist" | "spii" | "language"
            | "content_blocked",
        ) => Some(ErrorKind::ContentPolicy),
        _ => None,
    };
    (code, known)
}
