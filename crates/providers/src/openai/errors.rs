use domain::{CallError, Charged, ErrorKind};
use security::header::HeaderMap;
use serde_json::Value;

use crate::http::{failed, read_code, retry_after};

/// An answer that is an error: <https://developers.openai.com/api/docs/guides/error-codes>.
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

/// The code, or the type if there is none, and what it means if it says more than the status.
fn read(error: &Value) -> (Option<String>, Option<ErrorKind>) {
    let code = read_code(&error["code"]);
    let kind = read_code(&error["type"]).filter(|kind| kind != "error");
    let known = [&code, &kind].into_iter().flatten();
    let known = known.filter_map(|code| known_kind(code)).next();
    (code.or(kind), known)
}

fn known_kind(code: &str) -> Option<ErrorKind> {
    match code {
        // They come as a 429, but waiting does not help.
        "insufficient_quota" | "credit_balance_exhausted" | "organization_usage_limit_exceeded" => {
            Some(ErrorKind::Billing)
        }
        _ if code.ends_with("_spend_limit_exceeded") => Some(ErrorKind::Billing),
        _ if code.ends_with("_policy_violation") => Some(ErrorKind::ContentPolicy),
        "context_length_exceeded" => Some(ErrorKind::ContextTooLong),
        "rate_limit_exceeded" | "slow_down" => Some(ErrorKind::RateLimit),
        "invalid_prompt" | "invalid_encrypted_content" => Some(ErrorKind::InvalidRequest),
        _ => None,
    }
}
