//! Models that run on this computer: <https://docs.ollama.com/api>.

mod decoder;
mod request;

use std::sync::Arc;

use domain::{CallError, Charged, ErrorKind};
use security::header::HeaderMap;
use security::{Exit, LocalPath, Response};
use serde_json::{Value, json};

use crate::http::{failed, from_network, not_sent, receive};
use crate::{Answer, CallInput, Provider, Stream};
use decoder::Decoder;
use request::request_body;

const PROVIDER: &str = "ollama";
/// Format of the replay records: only the text.
const FORMAT: &str = "ollama.chat.v1";
/// The code of the error of a model that does not run on this computer.
pub const IN_CLOUD: &str = "local_model_in_cloud";
/// The longest name of a model, in bytes.
const MAX_NAME: usize = 200;

pub struct Ollama {
    exit: Arc<Exit>,
}

/// A model that is on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    /// In tokens.
    pub largest_context: u32,
}

impl Ollama {
    pub fn new(exit: Arc<Exit>) -> Self {
        Self { exit }
    }

    /// The models that can talk, without those of the cloud.
    pub async fn installed(&self) -> Result<Vec<Installed>, CallError> {
        let list = self.ask(LocalPath::Tags, vec![]).await?;
        let mut installed = Vec::new();
        for model in list["models"].as_array().into_iter().flatten() {
            let Some(name) = model["name"].as_str().filter(|_| !is_remote(model)) else {
                continue;
            };
            match self.check(name).await {
                Ok(found) => installed.push(found),
                Err(error) if matches!(error.kind, ErrorKind::Network | ErrorKind::Timeout) => {
                    return Err(error);
                }
                // It is in the cloud, cannot talk, is broken or has just been deleted.
                Err(_) => {}
            }
        }
        Ok(installed)
    }

    /// Makes sure that a model runs on this computer. An `InvalidRequest` if it cannot be used.
    pub async fn check(&self, name: &str) -> Result<Installed, CallError> {
        let valid = |letter: char| !letter.is_control();
        if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(valid) {
            return Err(not_sent());
        }
        let in_cloud = || CallError {
            code: Some(IN_CLOUD.into()),
            ..not_sent()
        };
        if is_cloud_name(name) {
            return Err(in_cloud());
        }
        let body = json!({ "model": name }).to_string().into_bytes();
        let details = self.ask(LocalPath::Show, body).await?;
        if is_remote(&details) {
            return Err(in_cloud());
        }
        // Older versions do not say it.
        let can = details["capabilities"].as_array();
        if can.is_some_and(|list| !list.iter().any(|one| one == "completion")) {
            return Err(not_sent());
        }
        Ok(Installed {
            name: name.into(),
            largest_context: read_context(&details).ok_or_else(not_sent)?,
        })
    }

    /// An answer that is not a stream.
    async fn ask(&self, path: LocalPath, body: Vec<u8>) -> Result<Value, CallError> {
        let response = self.exit.send_local(path, body).await;
        let response = response.map_err(from_network)?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(from_network)?;
        if status != 200 {
            return Err(from_answer(status, &HeaderMap::new(), &body));
        }
        serde_json::from_slice(&body).map_err(|_| failed(ErrorKind::Network))
    }
}

impl Provider for Ollama {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn format(&self) -> &'static str {
        FORMAT
    }

    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>> {
        Box::pin(async move {
            // It could have changed since it was saved.
            self.check(&input.model).await?;
            let body = request_body(&input).map_err(|_| not_sent())?;
            let response: Response = self
                .exit
                .send_local(LocalPath::Chat, body)
                .await
                .map_err(from_network)?;
            receive::<Decoder>(response, from_answer).await
        })
    }
}

/// Ollama has no codes. Its text is only read to know if the conversation is too long.
fn from_answer(status: u16, _: &HeaderMap, body: &[u8]) -> CallError {
    let kind = match status {
        400 if String::from_utf8_lossy(body).contains("context length") => {
            ErrorKind::ContextTooLong
        }
        500.. => ErrorKind::Overloaded,
        _ => ErrorKind::InvalidRequest,
    };
    CallError {
        // It never costs money.
        charged: Charged::No,
        ..failed(kind)
    }
}

/// If Ollama gets this model, or this reply, from another computer.
fn is_remote(value: &Value) -> bool {
    let set = |field: &str| {
        value
            .get(field)
            .is_some_and(|one| !one.is_null() && one != "")
    };
    set("remote_host") || set("remote_model")
}

/// Ollama sends these names to its cloud without looking at what is installed.
fn is_cloud_name(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let tag = name.rsplit_once(':').map(|(_, tag)| tag.trim());
    tag.is_some_and(|tag| tag == "cloud" || !tag.contains('/') && tag.ends_with("-cloud"))
}

fn read_context(details: &Value) -> Option<u32> {
    let info = &details["model_info"];
    let family = info["general.architecture"].as_str()?;
    let context = info[format!("{family}.context_length")].as_u64()?;
    u32::try_from(context).ok().filter(|tokens| *tokens > 0)
}

#[cfg(test)]
mod tests {
    use domain::{Id, StopReason};
    use security::testing::{LocalServer, exit_to_local};
    use serde_json::json;

    use super::*;
    use crate::Sent;

    const TEXT: &str = include_str!("../fixtures/ollama/text.txt");

    fn answer(status: u16, body: &str) -> Vec<String> {
        let length = body.len();
        vec![format!(
            "HTTP/1.1 {status} X\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )]
    }

    fn details(context: u32) -> Vec<String> {
        let info = json!({ "general.architecture": "qwen3", "qwen3.context_length": context });
        answer(200, &json!({ "model_info": info }).to_string())
    }

    fn input(model: &str) -> CallInput {
        CallInput {
            call_id: Id::new(),
            instance_id: Id::new(),
            model: model.into(),
            policy: "Be brief.".into(),
            instructions: None,
            history: vec![Sent::User("Hola".into())],
            context_window: 8_192,
            max_output: 2_048,
            effort: None,
        }
    }

    /// Ollama with these answers when it is asked for the details and for a reply.
    async fn server(show: Vec<String>, chat: Vec<String>) -> (LocalServer, Ollama) {
        let server = LocalServer::start(vec![("/api/show", show), ("/api/chat", chat)]).await;
        let ollama = Ollama::new(Arc::new(exit_to_local(server.address)));
        (server, ollama)
    }

    /// The error of a call, and what the server received.
    async fn failed_call(show: Vec<String>, chat: Vec<String>) -> (CallError, Vec<String>) {
        let (server, ollama) = server(show, chat).await;
        let error = ollama.call(input("qwen3:0.6b")).await.err().unwrap();
        (error, server.requests())
    }

    #[tokio::test]
    async fn a_reply_arrives_whole() {
        let (server, ollama) = server(details(40_960), answer(200, TEXT)).await;
        let mut reply = ollama.call(input("qwen3:0.6b")).await.unwrap();
        let mut last = None;
        while let Some(event) = reply.next().await.unwrap() {
            last = Some(event);
        }
        let completed = |event| match event {
            domain::Event::Finished { reason, .. } => reason == StopReason::Completed,
            _ => false,
        };
        assert!(last.is_some_and(completed));
        assert_eq!(reply.replay().unwrap().format, ollama.format());
        let requests = server.requests();
        assert!(requests[0].starts_with("POST /api/show "));
        assert!(requests[0].ends_with("{\"model\":\"qwen3:0.6b\"}"));
        assert!(requests[1].starts_with("POST /api/chat "));
        assert!(requests[1].contains("\"num_ctx\":8192"));
    }

    #[tokio::test]
    async fn a_model_in_the_cloud_is_refused() {
        // Also if it was here when it was saved.
        for field in ["remote_host", "remote_model"] {
            let show = answer(200, &json!({ field: "https://ollama.com" }).to_string());
            let (error, requests) = failed_call(show, answer(200, TEXT)).await;
            assert_eq!(error.code.as_deref(), Some(IN_CLOUD));
            assert_eq!(error.charged, Charged::No);
            assert_eq!(requests.len(), 1, "the conversation was sent");
        }
        // Ollama sends these names to its cloud, whatever is installed.
        let (server, ollama) = server(details(40_960), answer(200, TEXT)).await;
        for name in [
            "qwen3:cloud",
            "qwen3:0.6b-cloud",
            "a/b:CLOUD ",
            "qwen3:0.6b:Cloud",
        ] {
            let error = ollama.call(input(name)).await.err().unwrap();
            assert_eq!(error.code.as_deref(), Some(IN_CLOUD), "{name}");
        }
        assert_eq!(server.requests().len(), 0);
        for name in ["cloud:8b", "my-cloud", "a.b:5000/x-cloud"] {
            assert!(ollama.check(name).await.is_ok(), "{name}");
        }
    }

    #[tokio::test]
    async fn the_installed_models_are_listed() {
        let tags = json!({ "models": [
            { "name": "qwen3:0.6b" },
            { "name": "gpt-oss:20b-cloud" },
            { "name": "far", "remote_host": "https://ollama.com" },
            { "name": "far", "remote_model": "x" },
            { "name": "bad\nname" },
            { "name": "x".repeat(201) },
            { "size": 5 },
        ]});
        let server = LocalServer::start(vec![
            ("/api/tags", answer(200, &tags.to_string())),
            ("/api/show", details(40_960)),
        ])
        .await;
        let ollama = Ollama::new(Arc::new(exit_to_local(server.address)));
        let expected = Installed {
            name: "qwen3:0.6b".into(),
            largest_context: 40_960,
        };
        assert_eq!(ollama.installed().await, Ok(vec![expected]));
        assert_eq!(server.requests().len(), 2);
    }

    #[tokio::test]
    async fn a_broken_model_does_not_hide_the_others() {
        let tags = json!({ "models": [{ "name": "broken" }] }).to_string();
        let server = LocalServer::start(vec![
            ("/api/tags", answer(200, &tags)),
            ("/api/show", answer(500, "{}")),
        ])
        .await;
        let ollama = Ollama::new(Arc::new(exit_to_local(server.address)));
        assert_eq!(ollama.installed().await, Ok(vec![]));
    }

    #[tokio::test]
    async fn only_models_that_can_talk_are_listed() {
        let tags = json!({ "models": [{ "name": "x" }] }).to_string();
        let info = json!({ "general.architecture": "a", "a.context_length": 8_192 });
        for (show, listed) in [
            (
                json!({ "model_info": info, "capabilities": ["completion"] }),
                1,
            ),
            (
                json!({ "model_info": info, "capabilities": ["embedding"] }),
                0,
            ),
            (json!({ "model_info": info }), 1),
            (json!({ "model_info": {} }), 0),
            (json!({}), 0),
        ] {
            let server = LocalServer::start(vec![
                ("/api/tags", answer(200, &tags)),
                ("/api/show", answer(200, &show.to_string())),
            ])
            .await;
            let ollama = Ollama::new(Arc::new(exit_to_local(server.address)));
            assert_eq!(ollama.installed().await.unwrap().len(), listed, "{show}");
        }
    }

    #[tokio::test]
    async fn each_error_has_its_kind() {
        use ErrorKind::*;
        let recorded = |text: &'static str| {
            let (status, body) = text.split_once('\n').unwrap();
            (status.parse().unwrap(), body)
        };
        let long = recorded(include_str!("../fixtures/ollama/error-too-long.txt"));
        let model = recorded(include_str!("../fixtures/ollama/error-model.txt"));
        for ((status, body), kind) in [
            (long, ContextTooLong),
            (model, InvalidRequest),
            ((400, "{\"error\":\"SECRET\"}"), InvalidRequest),
            ((302, ""), InvalidRequest),
            ((500, "{\"error\":\"SECRET\"}"), Overloaded),
            ((503, ""), Overloaded),
        ] {
            let (error, _) = failed_call(details(8_192), answer(status, body)).await;
            assert_eq!((error.kind, error.charged), (kind, Charged::No), "{status}");
            assert!(!format!("{error} {error:?}").contains("SECRET"));
            let (error, _) = failed_call(answer(status, body), vec![]).await;
            assert_eq!(error.kind, kind);
        }
    }

    #[tokio::test]
    async fn ollama_can_be_closed() {
        let nobody = "127.0.0.1:1".parse().unwrap();
        let ollama = Ollama::new(Arc::new(exit_to_local(nobody)));
        let error = ollama.installed().await.unwrap_err();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::Network, Charged::No)
        );
        let error = ollama.call(input("x")).await.err().unwrap();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::Network, Charged::No)
        );
    }
}
