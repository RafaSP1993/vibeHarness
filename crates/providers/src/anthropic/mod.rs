//! Messages of Claude: <https://platform.claude.com/docs/en/api/messages/create>.

mod decoder;
mod errors;
mod request;

use std::sync::Arc;

use security::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use security::{Auth, Exit, Method, Purpose, Request};

use crate::http::{from_network, not_sent, receive};
use crate::{Answer, CallInput, Provider, Stream};
use decoder::Decoder;
use errors::from_answer;
use request::request_body;

const URL: &str = "https://api.anthropic.com/v1/messages";
const VERSION: &str = "2026-10-21";
/// Format of the replay records.
const FORMAT: &str = "anthropic.messages.v1";

pub struct Anthropic {
    exit: Arc<Exit>,
}

impl Anthropic {
    pub fn new(exit: Arc<Exit>) -> Self {
        Self { exit }
    }
}

impl Provider for Anthropic {
    fn id(&self) -> &'static str {
        "anthropic"
    }

    fn format(&self) -> &'static str {
        FORMAT
    }

    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>> {
        Box::pin(async move {
            let body = request_body(&input).map_err(|_| not_sent())?;
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
            headers.insert("anthropic-version", HeaderValue::from_static(VERSION));
            let request = Request {
                purpose: Purpose::Provider {
                    id: self.id().into(),
                    auth: Auth::Header("x-api-key"),
                },
                method: Method::POST,
                url: URL.into(),
                headers,
                body,
            };
            let response = self.exit.send(request).await.map_err(from_network)?;
            receive::<Decoder>(response, from_answer).await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use domain::{CallError, Charged, ErrorKind, StopReason};
    use security::testing::{PUBLIC, Server, exit_to, exit_without_keys};
    use serde_json::json;

    use super::*;
    use crate::Sent;
    use crate::testing::{answer, input, parts, read, reason, stream, wide};

    const TEXT: &str = include_str!("../fixtures/anthropic/text.txt");

    fn claude(server: &Server) -> Anthropic {
        Anthropic::new(Arc::new(exit_to(server, wide())))
    }

    async fn error_of(parts: Vec<String>) -> CallError {
        let server = Server::start(PUBLIC, parts).await;
        claude(&server).call(input()).await.err().unwrap()
    }

    /// An error as the documentation shows it.
    fn body(kind: &str, message: &str, code: Option<&str>) -> String {
        let details = code.map(|code| json!({ "error_code": code }));
        let error = json!({ "type": kind, "message": message, "details": details });
        json!({ "type": "error", "error": error, "request_id": "req_01Invented" }).to_string()
    }

    #[tokio::test]
    async fn a_reply_arrives_whole() {
        // The connection stays open: the end is in the stream.
        let (left, right) = TEXT.split_at(700);
        let server = Server::start(PUBLIC, stream(&[left, right])).await;
        let mut reply = claude(&server).call(input()).await.unwrap();
        let (events, error) = read(&mut *reply).await;
        assert_eq!(error, None);
        assert_eq!(reason(&events), (StopReason::Completed, "end_turn"));
        assert_eq!(parts(&events).len(), 1);
        assert_eq!(reply.replay().unwrap().format, FORMAT);
    }

    #[tokio::test]
    async fn the_key_only_goes_to_anthropic() {
        let server = Server::start(PUBLIC, stream(&[TEXT])).await;
        claude(&server).call(input()).await.unwrap();
        let request = server.last_request();
        assert!(request.starts_with("POST /v1/messages HTTP/1.1\r\n"));
        for expected in [
            "host: api.anthropic.com\r\n",
            "x-api-key: INVENTED-KEY\r\n",
            "anthropic-version: 2026-10-21\r\n",
            "content-type: application/json\r\n",
            "\"text\":\"Hola\"",
        ] {
            assert!(request.contains(expected), "{request}");
        }
        assert!(!request.contains("authorization"));
        assert_eq!(request.matches("INVENTED-KEY").count(), 1);

        let without_key = Anthropic::new(Arc::new(exit_without_keys(&server)));
        let error = without_key.call(input()).await.err().unwrap();
        assert_eq!((error.kind, error.charged), (ErrorKind::Auth, Charged::No));
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn each_error_has_its_kind() {
        use Charged::{No, Unknown};
        use ErrorKind::*;
        let spent = "enforced_spend_limit_reached";
        let long = "prompt is too long: 1000001 tokens > 1000000 maximum";
        for (status, kind, message, code, expected, charged) in [
            (401, "authentication_error", "x", None, Auth, No),
            (403, "permission_error", "x", None, Auth, No),
            (402, "billing_error", "x", None, Billing, No),
            (429, "rate_limit_error", "x", Some(spent), Billing, No),
            (429, "rate_limit_error", "x", None, RateLimit, No),
            (413, "request_too_large", "x", None, ContextTooLong, No),
            (400, "invalid_request_error", long, None, ContextTooLong, No),
            (400, "invalid_request_error", "x", None, InvalidRequest, No),
            (404, "not_found_error", "x", None, InvalidRequest, No),
            (500, "api_error", "x", None, Overloaded, Unknown),
            (504, "timeout_error", "x", None, Overloaded, Unknown),
            (529, "overloaded_error", "x", None, Overloaded, Unknown),
        ] {
            let error = error_of(answer(status, "", &body(kind, message, code))).await;
            assert_eq!((error.kind, error.charged), (expected, charged), "{status}");
            assert_eq!(error.code.as_deref(), Some(code.unwrap_or(kind)));
        }
        // Without the body that it should have, or sent to another place, which is never followed.
        for (status, expected) in [(401, Auth), (413, ContextTooLong), (302, InvalidRequest)] {
            let error = error_of(answer(
                status,
                "location: https://example.com/\r\n",
                "<html>",
            ));
            let error = error.await;
            assert_eq!((error.kind, error.code), (expected, None), "{status}");
        }
    }

    #[tokio::test]
    async fn the_time_to_wait_is_read() {
        let error = error_of(answer(429, "retry-after: 7\r\n", "")).await;
        assert_eq!(error.retry_after, Some(Duration::from_secs(7)));
    }

    #[tokio::test]
    async fn no_error_contains_the_text_of_the_provider() {
        for body in [
            body("invalid_request_error", "You said: SECRET", None),
            body("It says: SECRET", "SECRET", Some("SECRET words")),
        ] {
            let error = error_of(answer(400, "", &body)).await;
            assert!(!format!("{error} {error:?}").contains("SECRET"));
        }
    }

    #[tokio::test]
    async fn a_record_that_is_not_ours_is_not_sent() {
        let server = Server::start(PUBLIC, stream(&[TEXT])).await;
        let mut broken = input();
        broken.history.push(Sent::Replay {
            record: b"{}".to_vec(),
            same_start: true,
        });
        let error = claude(&server).call(broken).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::InvalidRequest, Charged::No)
        );
        assert_eq!(server.connections(), 0);
    }
}
