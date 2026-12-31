//! The models of this computer. Nothing else of the app can reach an internal address.
#![expect(clippy::disallowed_types, reason = "this is a part of the only exit")]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Method, redirect, retry};

use super::exit::{Exit, NetworkError, Response, explain};

/// Where Ollama listens. Nobody can change it.
const ADDRESS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 11434);
/// It is this computer: if it does not answer now, it is closed.
const CONNECT: Duration = Duration::from_secs(2);
/// Loading a large model takes minutes. There is no limit for a whole reply, which can be slow.
const SILENCE: Duration = Duration::from_secs(10 * 60);
/// Bytes of an answer.
const ANSWER: u64 = 20 * 1024 * 1024;

/// All that the app can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalPath {
    Chat,
    Tags,
    Show,
}

/// Its own connections, without keys, proxy or redirects.
pub(super) struct Local {
    client: reqwest::Client,
    address: SocketAddr,
    answer: u64,
}

impl Local {
    pub(super) fn new() -> Result<Self, NetworkError> {
        Self::at(ADDRESS, ANSWER)
    }

    /// Only the tests use another address.
    pub(super) fn at(address: SocketAddr, answer: u64) -> Result<Self, NetworkError> {
        let client = reqwest::Client::builder()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .no_proxy()
            .referer(false)
            .connect_timeout(CONNECT)
            .read_timeout(SILENCE)
            .build()
            .map_err(|_| NetworkError::Failed)?;
        Ok(Self {
            client,
            address,
            answer,
        })
    }
}

impl Exit {
    /// Asks the server of the models of this computer, with a body in JSON.
    pub async fn send_local(
        &self,
        path: LocalPath,
        body: Vec<u8>,
    ) -> Result<Response, NetworkError> {
        let (method, path) = match path {
            LocalPath::Chat => (Method::POST, "/api/chat"),
            LocalPath::Tags => (Method::GET, "/api/tags"),
            LocalPath::Show => (Method::POST, "/api/show"),
        };
        let local = &self.local;
        let answer = local
            .client
            .request(method, format!("http://{}{path}", local.address))
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .body(body)
            .send()
            .await;
        let inner = answer.map_err(|error| explain(&error))?;
        Ok(Response::new(inner, local.answer))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use reqwest::Method;
    use reqwest::header::HeaderMap;
    use tokio::net::TcpListener;

    use super::*;
    use crate::network::exit::{NetworkLimits, Purpose, Request};
    use crate::network::testing::{HOST, LocalServer, OK, exit_to_local};
    use crate::{Exit, MemoryKeys, NetworkError};

    #[test]
    fn the_address_is_fixed() {
        assert_eq!(ADDRESS.to_string(), "127.0.0.1:11434");
        let exit = Exit::new(Arc::new(MemoryKeys::default()), NetworkLimits::default()).unwrap();
        assert_eq!(exit.local.address, ADDRESS);
    }

    #[tokio::test]
    async fn only_these_three_paths_exist() {
        let paths = ["/api/chat", "/api/tags", "/api/show"];
        let answers = paths.map(|path| (path, vec![OK.into()])).to_vec();
        let server = LocalServer::start(answers).await;
        let exit = exit_to_local(server.address);
        for (path, start) in [
            (LocalPath::Chat, "POST /api/chat HTTP/1.1\r\n"),
            (LocalPath::Tags, "GET /api/tags HTTP/1.1\r\n"),
            (LocalPath::Show, "POST /api/show HTTP/1.1\r\n"),
        ] {
            let response = exit.send_local(path, b"{}".to_vec()).await.unwrap();
            assert_eq!(response.bytes().await.unwrap(), b"ok");
            let sent = server.requests().pop().unwrap();
            assert!(sent.starts_with(start) && sent.ends_with("{}"), "{sent}");
        }
    }

    #[tokio::test]
    async fn no_key_goes_to_the_local_server() {
        let server = LocalServer::start(vec![("/api/chat", vec![OK.into()])]).await;
        let exit = exit_to_local(server.address);
        let body = b"{}".to_vec();
        exit.send_local(LocalPath::Chat, body).await.unwrap();
        let sent = server.requests().pop().unwrap().to_lowercase();
        let head = sent.split("\r\n\r\n").next().unwrap();
        let name = |line: &'_ str| line.split(':').next().unwrap().to_owned();
        let mut names: Vec<_> = head.lines().skip(1).map(name).collect();
        names.sort_unstable();
        assert_eq!(names, ["accept", "content-length", "content-type", "host"]);
        assert!(!sent.contains("invented-key"));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let other = LocalServer::start(vec![("/", vec![OK.into()])]).await;
        let redirect = format!(
            "HTTP/1.1 307 X\r\nlocation: http://{}/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            other.address
        );
        let server = LocalServer::start(vec![("/api/chat", vec![redirect])]).await;
        let exit = exit_to_local(server.address);
        let response = exit.send_local(LocalPath::Chat, vec![]).await.unwrap();
        assert_eq!(response.status(), 307);
        assert_eq!(other.requests().len(), 0);
    }

    #[tokio::test]
    async fn ollama_closed_is_known_in_seconds() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let started = Instant::now();
        let exit = exit_to_local(address);
        let answer = exit.send_local(LocalPath::Tags, vec![]);
        assert_eq!(answer.await.unwrap_err(), NetworkError::Unreachable);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn an_answer_has_a_limit() {
        let head = "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n".to_owned();
        let server =
            LocalServer::start(vec![("/api/tags", vec![head, "x".repeat(1_000_001)])]).await;
        let exit = exit_to_local(server.address);
        let response = exit.send_local(LocalPath::Tags, vec![]).await.unwrap();
        assert_eq!(response.bytes().await, Err(NetworkError::TooLarge));
    }

    #[tokio::test]
    async fn a_tool_still_cannot_reach_this_computer() {
        let server = LocalServer::start(vec![("/api/tags", vec![OK.into()])]).await;
        let exit = exit_to_local(server.address);
        for host in ["127.0.0.1", "localhost", "[::1]"] {
            for (scheme, port) in [("http", 11434), ("https", server.address.port())] {
                let request = Request {
                    purpose: Purpose::Tool {
                        approved_host: domain::Host::parse(HOST).unwrap(),
                    },
                    method: Method::GET,
                    url: format!("{scheme}://{host}:{port}/api/tags"),
                    headers: HeaderMap::new(),
                    body: vec![],
                };
                let error = exit.send(request).await.unwrap_err();
                assert!(matches!(error, NetworkError::Blocked(_)), "{host}: {error}");
            }
        }
        assert_eq!(server.requests().len(), 0);
    }
}
