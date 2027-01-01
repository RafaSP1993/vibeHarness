//! Responses of OpenAI: <https://developers.openai.com/api/reference/resources/responses/methods/create>.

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

const URL: &str = "https://api.openai.com/v1/responses";
/// Format of the replay records.
const FORMAT: &str = "openai.responses.v1";

pub struct OpenAi {
    exit: Arc<Exit>,
}

impl OpenAi {
    pub fn new(exit: Arc<Exit>) -> Self {
        Self { exit }
    }
}

impl Provider for OpenAi {
    fn id(&self) -> &'static str {
        "openai"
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
                    auth: Auth::Bearer,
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

    const TEXT: &str = include_str!("../fixtures/openai/text.txt");

    fn openai(server: &Server) -> OpenAi {
        OpenAi::new(Arc::new(exit_to(server, wide())))
    }

    async fn error_of(parts: Vec<String>) -> CallError {
        let server = Server::start(PUBLIC, parts).await;
        openai(&server).call(input()).await.err().unwrap()
    }

    fn body(kind: &str, message: &str, code: Option<&str>) -> String {
        let error = json!({ "message": message, "type": kind, "param": null, "code": code });
        json!({ "error": error }).to_string()
    }

    #[tokio::test]
    async fn a_reply_arrives_whole() {
        // The connection stays open: the end is in the stream.
        let (left, right) = TEXT.split_at(700);
        let server = Server::start(PUBLIC, stream(&[left, right])).await;
        let mut reply = openai(&server).call(input()).await.unwrap();
        let (events, error) = read(&mut *reply).await;
        assert_eq!(error, None);
        assert_eq!(reason(&events), (StopReason::Completed, "completed"));
        assert_eq!(parts(&events).len(), 1);
        assert_eq!(reply.replay().unwrap().format, FORMAT);
    }

    #[tokio::test]
    async fn the_key_only_goes_to_openai() {
        let server = Server::start(PUBLIC, stream(&[TEXT])).await;
        openai(&server).call(input()).await.unwrap();
        let request = server.last_request();
        assert!(request.starts_with("POST /v1/responses HTTP/1.1\r\n"));
        for expected in [
            "host: api.openai.com\r\n",
            "authorization: Bearer INVENTED-KEY\r\n",
            "content-type: application/json\r\n",
            "\"content\":\"Hola\"",
            "\"store\":false",
        ] {
            assert!(request.contains(expected), "{request}");
        }
        assert_eq!(request.matches("INVENTED-KEY").count(), 1);

        let without_key = OpenAi::new(Arc::new(exit_without_keys(&server)));
        let error = without_key.call(input()).await.err().unwrap();
        assert_eq!((error.kind, error.charged), (ErrorKind::Auth, Charged::No));
        assert_eq!(server.connections(), 1);
    }

    #[tokio::test]
    async fn each_error_has_its_kind() {
        use Charged::{No, Unknown};
        use ErrorKind::*;
        for (status, code, expected, charged) in [
            (401, "invalid_api_key", Auth, No),
            (403, "unsupported_country_region_territory", Auth, No),
            (403, "misalignment_policy_violation", ContentPolicy, No),
            (429, "rate_limit_exceeded", RateLimit, No),
            (429, "slow_down", RateLimit, No),
            (400, "context_length_exceeded", ContextTooLong, No),
            (413, "x", ContextTooLong, No),
            (400, "invalid_encrypted_content", InvalidRequest, No),
            (404, "model_not_found", InvalidRequest, No),
            (500, "server_error", Overloaded, Unknown),
            (503, "server_is_overloaded", Overloaded, Unknown),
        ] {
            let error = error_of(answer(status, "", &body("x", "x", Some(code)))).await;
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

    /// It comes as a 429, like the limits that end by waiting.
    #[tokio::test]
    async fn an_account_without_money_does_not_retry() {
        for (kind, code) in [
            ("insufficient_quota", Some("insufficient_quota")),
            ("insufficient_quota", None),
            ("x", Some("credit_balance_exhausted")),
            ("x", Some("organization_spend_limit_exceeded")),
            ("x", Some("project_spend_limit_exceeded")),
            ("x", Some("api_key_spend_limit_exceeded")),
            ("x", Some("organization_usage_limit_exceeded")),
        ] {
            let error = error_of(answer(429, "", &body(kind, "x", code))).await;
            assert_eq!(
                (error.kind, error.charged),
                (ErrorKind::Billing, Charged::No)
            );
            assert_eq!(error.code.as_deref(), Some(code.unwrap_or(kind)));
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
        let error = openai(&server).call(broken).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::InvalidRequest, Charged::No)
        );
        assert_eq!(server.connections(), 0);
    }
}
