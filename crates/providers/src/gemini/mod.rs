//! Interactions of Gemini: <https://ai.google.dev/api/interactions-api>.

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

const URL: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// Format of the replay records.
const FORMAT: &str = "gemini.interactions.v1";

pub struct Gemini {
    exit: Arc<Exit>,
}

impl Gemini {
    pub fn new(exit: Arc<Exit>) -> Self {
        Self { exit }
    }
}

impl Provider for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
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
            let request = Request {
                purpose: Purpose::Provider {
                    id: self.id().into(),
                    auth: Auth::Header("x-goog-api-key"),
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
    use serde_json::{Value, json};

    use super::*;
    use crate::Sent;
    use crate::testing::{answer, input, parts, read, reason, stream, wide};

    const TEXT: &str = include_str!("../fixtures/gemini/text.txt");

    fn gemini(server: &Server) -> Gemini {
        Gemini::new(Arc::new(exit_to(server, wide())))
    }

    async fn error_of(parts: Vec<String>) -> CallError {
        let server = Server::start(PUBLIC, parts).await;
        gemini(&server).call(input()).await.err().unwrap()
    }

    fn body(code: &Value, message: &str) -> String {
        json!({ "error": { "code": code, "message": message } }).to_string()
    }

    #[tokio::test]
    async fn a_reply_arrives_whole() {
        // The connection stays open: the end is in the stream.
        let (left, right) = TEXT.split_at(700);
        let server = Server::start(PUBLIC, stream(&[left, right])).await;
        let mut reply = gemini(&server).call(input()).await.unwrap();
        let (events, error) = read(&mut *reply).await;
        assert_eq!(error, None);
        assert_eq!(reason(&events), (StopReason::Completed, "completed"));
        assert_eq!(parts(&events).len(), 1);
        assert_eq!(reply.replay().unwrap().format, FORMAT);
    }

    #[tokio::test]
    async fn the_key_is_not_in_the_address() {
        let server = Server::start(PUBLIC, stream(&[TEXT])).await;
        gemini(&server).call(input()).await.unwrap();
        let request = server.last_request();
        assert!(request.starts_with("POST /v1beta/interactions HTTP/1.1\r\n"));
        for expected in [
            "host: generativelanguage.googleapis.com\r\n",
            "x-goog-api-key: INVENTED-KEY\r\n",
            "content-type: application/json\r\n",
            "\"text\":\"Hola\"",
            "\"store\":false",
        ] {
            assert!(request.contains(expected), "{request}");
        }
        assert_eq!(request.matches("INVENTED-KEY").count(), 1);

        let without_key = Gemini::new(Arc::new(exit_without_keys(&server)));
        let error = without_key.call(input()).await.err().unwrap();
        assert_eq!((error.kind, error.charged), (ErrorKind::Auth, Charged::No));
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn each_error_has_its_kind() {
        use Charged::{No, Unknown};
        use ErrorKind::*;
        let long = "The input token count (1048577) exceeds the maximum number of tokens allowed";
        for (status, code, message, expected, charged) in [
            (400, "invalid_request", "x", InvalidRequest, No),
            (400, "invalid_request", long, ContextTooLong, No),
            (400, "failed_precondition", "x", Billing, No),
            (400, "safety", "x", ContentPolicy, No),
            (400, "prohibited_content", "x", ContentPolicy, No),
            (401, "authentication", "x", Auth, No),
            (402, "payment_required", "x", Billing, No),
            (403, "permission_denied", "x", Auth, No),
            (404, "model_not_found", "x", InvalidRequest, No),
            (413, "x", "x", ContextTooLong, No),
            (429, "rate_limit_exceeded", "x", RateLimit, No),
            (429, "quota_exceeded", "x", RateLimit, No),
            (500, "api_error", "x", Overloaded, Unknown),
            (503, "service_unavailable", "x", Overloaded, Unknown),
            (504, "deadline_exceeded", "x", Overloaded, Unknown),
        ] {
            let error = error_of(answer(status, "", &body(&json!(code), message))).await;
            assert_eq!((error.kind, error.charged), (expected, charged), "{code}");
            assert_eq!(error.code.as_deref(), Some(code));
        }
        // Without the body that it should have, or sent to another place, which is never followed.
        for (status, expected) in [(401, Auth), (429, RateLimit), (302, InvalidRequest)] {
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
            body(&json!("invalid_request"), "You said: SECRET"),
            body(&json!("It says: SECRET"), "SECRET"),
            body(&json!({ "SECRET": 1 }), "SECRET"),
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
        let error = gemini(&server).call(broken).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::InvalidRequest, Charged::No)
        );
        assert_eq!(server.connections(), 0);
    }
}
