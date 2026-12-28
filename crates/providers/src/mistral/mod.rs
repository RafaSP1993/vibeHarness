//! Chat Completions of Mistral: <https://docs.mistral.ai/api/endpoint/chat>.

mod decoder;
mod errors;
mod request;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use domain::{CallError, Charged, ErrorKind, Event, Replay};
use security::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use security::{Auth, Exit, Method, Purpose, Request, Response};

use crate::{Answer, CallInput, Provider, Stream};
use decoder::Decoder;
use errors::{from_answer, from_network};
use request::request_body;

const URL: &str = "https://api.mistral.ai/v1/chat/completions";
/// Format of the replay records.
const FORMAT: &str = "mistral.chat.v1";
/// The most that we keep of a name or a code of the provider, in bytes.
const MAX_NAME: usize = 64;
/// The most that we read of an error, in bytes.
const MAX_ERROR: usize = 64 * 1024;
/// The longest that we wait for it.
const ERROR_TIME: Duration = Duration::from_secs(3);

pub struct Mistral {
    exit: Arc<Exit>,
}

impl Mistral {
    pub fn new(exit: Arc<Exit>) -> Self {
        Self { exit }
    }
}

impl Provider for Mistral {
    fn format(&self) -> &'static str {
        FORMAT
    }

    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>> {
        Box::pin(async move {
            let body = request_body(&input).map_err(|_| CallError {
                kind: ErrorKind::InvalidRequest,
                code: None,
                retry_after: None,
                charged: Charged::No,
            })?;
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
            let request = Request {
                purpose: Purpose::Provider {
                    id: "mistral".into(),
                    auth: Auth::Bearer,
                },
                method: Method::POST,
                url: URL.into(),
                headers,
                body,
            };
            let mut response = self.exit.send(request).await.map_err(from_network)?;
            let status = response.status().as_u16();
            if status != 200 {
                let body = read_error(&mut response).await;
                return Err(from_answer(status, response.headers(), &body));
            }
            let reply: Box<dyn Stream> = Box::new(Reply {
                response,
                decoder: Decoder::default(),
                ready: VecDeque::new(),
                failed: None,
            });
            Ok(reply)
        })
    }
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

struct Reply {
    response: Response,
    decoder: Decoder,
    ready: VecDeque<Event>,
    /// It is given after the events that came before.
    failed: Option<CallError>,
}

impl Stream for Reply {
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
                    Ok(None) => Err(from_network(security::NetworkError::Failed)),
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

#[cfg(test)]
mod tests {
    use domain::{Id, StopReason};
    use security::NetworkLimits;
    use security::testing::{KEEP_OPEN, PUBLIC, Server, exit_to, exit_without_keys, limits};

    use super::*;
    use crate::Sent;

    const TEXT: &str = include_str!("../fixtures/mistral/text.txt");

    fn input() -> CallInput {
        CallInput {
            call_id: Id::new(),
            instance_id: Id::new(),
            model: "mistral-small-2603".into(),
            policy: "Be brief.".into(),
            instructions: None,
            history: vec![Sent::User("Hola".into())],
            max_output: 1_000,
        }
    }

    fn wide() -> NetworkLimits {
        NetworkLimits {
            answer: 1_000_000,
            ..limits()
        }
    }

    fn mistral(server: &Server, limits: NetworkLimits) -> Mistral {
        Mistral::new(Arc::new(exit_to(server, limits)))
    }

    /// An answer without a declared length, in several pieces.
    fn stream(pieces: &[&str]) -> Vec<String> {
        let head = format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n{KEEP_OPEN}\r\n\r\n");
        let chunk = |piece: &&str| format!("{:x}\r\n{piece}\r\n", piece.len());
        std::iter::once(head)
            .chain(pieces.iter().map(chunk))
            .collect()
    }

    fn answer(status: u16, headers: &str, body: &str) -> Vec<String> {
        let length = body.len();
        vec![format!(
            "HTTP/1.1 {status} X\r\ncontent-length: {length}\r\n{headers}connection: close\r\n\r\n{body}"
        )]
    }

    async fn error_of(parts: Vec<String>) -> CallError {
        let server = Server::start(PUBLIC, parts).await;
        let result = mistral(&server, wide()).call(input()).await;
        result.err().unwrap()
    }

    async fn read(stream: &mut dyn Stream) -> (Vec<Event>, Option<CallError>) {
        let mut events = Vec::new();
        loop {
            match stream.next().await {
                Ok(Some(event)) => events.push(event),
                Ok(None) => return (events, None),
                Err(error) => return (events, Some(error)),
            }
        }
    }

    #[tokio::test]
    async fn a_reply_arrives_whole() {
        // The connection stays open: the end is in the stream.
        let (left, right) = TEXT.split_at(500);
        let server = Server::start(PUBLIC, stream(&[left, right])).await;
        let mistral = mistral(&server, wide());
        let mut reply = mistral.call(input()).await.unwrap();
        let (events, error) = read(&mut *reply).await;
        assert_eq!(error, None);
        assert!(matches!(
            events.last(),
            Some(Event::Finished {
                reason: StopReason::Completed,
                ..
            })
        ));
        assert_eq!(reply.next().await, Ok(None));
        assert_eq!(reply.replay().unwrap().format, FORMAT);
        let request = server.last_request();
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
        for expected in [
            "authorization: Bearer INVENTED-KEY\r\n",
            "content-type: application/json\r\n",
            "\"content\":\"Hola\"",
        ] {
            assert!(request.contains(expected), "{request}");
        }
    }

    #[tokio::test]
    async fn each_error_has_its_kind() {
        use Charged::{No, Unknown};
        use ErrorKind::*;
        let zero = "x-ratelimit-limit-req-minute: 0\r\n";
        let some = "x-ratelimit-limit-req-minute: 10\r\n";
        let hold = r#"{"object":"error","code":2307}"#;
        let recorded = |text: &'static str| {
            let (status, body) = text.split_once('\n').unwrap();
            (status.parse().unwrap(), body)
        };
        let too_long = recorded(include_str!("../fixtures/mistral/error-too-long.txt"));
        let model = recorded(include_str!("../fixtures/mistral/error-model.txt"));
        let field = recorded(include_str!("../fixtures/mistral/error-field.txt"));
        let roles = recorded(include_str!("../fixtures/mistral/error-roles.txt"));
        for (status, headers, body, kind, charged, code) in [
            (401, "", r#"{"detail":"Invalid API Key"}"#, Auth, No, None),
            (403, "", "", Auth, No, None),
            (403, "", hold, Billing, No, Some("2307")),
            (402, "", r#"{"code":"2308"}"#, Billing, No, Some("2308")),
            (429, zero, "", Billing, No, None),
            (429, some, r#"{"code":"1300"}"#, RateLimit, No, Some("1300")),
            (too_long.0, "", too_long.1, ContextTooLong, No, Some("3059")),
            (model.0, "", model.1, InvalidRequest, No, Some("1500")),
            (field.0, "", field.1, InvalidRequest, No, Some("3051")),
            (roles.0, "", roles.1, InvalidRequest, No, Some("3230")),
            (404, "", "<html>", InvalidRequest, No, None),
            // Never followed.
            (
                302,
                "location: https://example.com/\r\n",
                "",
                InvalidRequest,
                No,
                None,
            ),
            (500, "", "", Overloaded, Unknown, None),
            (502, "", "", Overloaded, Unknown, None),
            (
                503,
                "",
                r#"{"code":"3505"}"#,
                Overloaded,
                Unknown,
                Some("3505"),
            ),
            (504, "", "", Overloaded, Unknown, None),
        ] {
            let error = error_of(answer(status, headers, body)).await;
            assert_eq!((error.kind, error.charged), (kind, charged), "{status}");
            assert_eq!(error.code.as_deref(), code, "{status}");
            assert_eq!(error.retry_after, None);
        }
    }

    #[tokio::test]
    async fn the_time_to_wait_is_read() {
        for (value, expected) in [
            ("7", Some(Duration::from_secs(7))),
            ("Wed, 21 Oct 2026 07:28:00 GMT", None),
            ("-1", None),
        ] {
            let error = error_of(answer(429, &format!("retry-after: {value}\r\n"), "")).await;
            assert_eq!(error.retry_after, expected);
        }
    }

    #[tokio::test]
    async fn an_error_does_not_wait_for_its_text() {
        let head = "HTTP/1.1 429 X\r\ncontent-length: 9\r\nconnection: keep-alive\r\n\r\n";
        let slow = NetworkLimits {
            silence: Duration::from_secs(30),
            total: Duration::from_secs(30),
            ..wide()
        };
        let server = Server::start(PUBLIC, vec![head.into()]).await;
        let mistral = mistral(&server, slow);
        let call = tokio::time::timeout(Duration::from_secs(10), mistral.call(input()));
        let error = call.await.expect("it waits").err().unwrap();
        assert_eq!(error.kind, ErrorKind::RateLimit);
    }

    #[tokio::test]
    async fn the_error_text_is_not_shown() {
        let body = r#"{"message":"You said: SECRET","type":"SECRET","code":"SECRET words"}"#;
        let error = error_of(answer(400, "", body)).await;
        assert!(!format!("{error} {error:?}").contains("SECRET"));
    }

    #[tokio::test]
    async fn a_cut_reply_keeps_what_arrived() {
        let close = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_owned();
        let cut = [vec![close], stream(&[&TEXT[..700]]).split_off(1)].concat();
        let short = NetworkLimits {
            silence: Duration::from_millis(200),
            ..wide()
        };
        for (parts, limits, kind) in [
            (cut, wide(), ErrorKind::Network),
            (stream(&[&TEXT[..700]]), short, ErrorKind::Timeout),
        ] {
            let server = Server::start(PUBLIC, parts).await;
            let mistral = mistral(&server, limits);
            let mut reply = mistral.call(input()).await.unwrap();
            let (events, error) = read(&mut *reply).await;
            assert_eq!(events.len(), 3, "{events:?}");
            let error = error.unwrap();
            assert_eq!((error.kind, error.charged), (kind, Charged::Unknown));
            assert!(reply.replay().is_err());
        }
    }

    #[tokio::test]
    async fn dropping_the_stream_closes_the_connection() {
        let server = Server::start(PUBLIC, stream(&[&TEXT[..700]])).await;
        let mistral = mistral(&server, wide());
        let mut reply = mistral.call(input()).await.unwrap();
        reply.next().await.unwrap();
        assert_eq!((server.connections(), server.closed()), (1, 0));
        drop(reply);
        for _ in 0..100 {
            if server.closed() == 1 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still open");
    }

    #[tokio::test]
    async fn what_was_not_sent_costs_nothing() {
        let server = Server::start(PUBLIC, stream(&[TEXT])).await;
        let without_key = Mistral::new(Arc::new(exit_without_keys(&server)));
        let error = without_key.call(input()).await.err().unwrap();
        assert_eq!((error.kind, error.charged), (ErrorKind::Auth, Charged::No));

        let mut broken = input();
        broken.history.push(Sent::Replay(b"{}".to_vec()));
        let error = mistral(&server, wide()).call(broken).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::InvalidRequest, Charged::No)
        );
        assert_eq!(server.connections(), 0);

        // An address that is not allowed.
        let other = Server::start("127.0.0.2", vec![]).await;
        let error = mistral(&other, wide()).call(input()).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::Network, Charged::No)
        );
    }
}
