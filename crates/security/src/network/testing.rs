//! A server and an exit that can reach it, only for tests. No release can include it.
#![expect(clippy::disallowed_types, reason = "the tests need a server")]

#[cfg(not(debug_assertions))]
compile_error!("this exit accepts an internal address");

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::Host;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

use super::exit::{Exit, Lookup, NetworkLimits, PublicOnly};
use super::local::Local;
use crate::{KeyStore, MemoryKeys, Secret};

pub const HOST: &str = "api.example.com";
/// Every provider with a key, and its host.
const PROVIDERS: [(&str, &str); 5] = [
    ("example", HOST),
    ("mistral", "api.mistral.ai"),
    ("anthropic", "api.anthropic.com"),
    ("openai", "api.openai.com"),
    ("gemini", "generativelanguage.googleapis.com"),
];
/// The tests treat this one as public, and the rest of `127.0.0.0/8` as internal.
pub const PUBLIC: &str = "127.0.0.1";
pub const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";

pub const KEEP_OPEN: &str = "connection: keep-alive";

/// A local HTTPS server with an invented certificate.
pub struct Server {
    pub(super) address: SocketAddr,
    certificate: reqwest::Certificate,
    pub(super) requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
}

impl Server {
    /// Answers every request with `parts`, waiting a little between them.
    pub async fn start(ip: &str, parts: Vec<String>) -> Self {
        let listener = TcpListener::bind((ip, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let hosts = PROVIDERS.map(|(_, host)| host.to_owned());
        let signed = rcgen::generate_simple_self_signed(hosts).unwrap();
        let der = signed.cert.der().clone();
        let key = PrivateKeyDer::Pkcs8(signed.signing_key.serialize_der().into());
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], key)
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicUsize::new(0));
        let server = Self {
            address,
            certificate: reqwest::Certificate::from_der(&der).unwrap(),
            requests: requests.clone(),
            connections: connections.clone(),
            closed: closed.clone(),
        };
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                connections.fetch_add(1, Ordering::SeqCst);
                let handshake = acceptor.accept(stream);
                let (parts, requests, closed) = (parts.clone(), requests.clone(), closed.clone());
                tokio::spawn(async move {
                    if let Ok(stream) = handshake.await {
                        answer(stream, |_| parts.clone(), &requests).await;
                        closed.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        server
    }

    /// How many connections ended.
    pub fn closed(&self) -> usize {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    pub fn last_request(&self) -> String {
        self.requests.lock().unwrap().last().unwrap().clone()
    }
}

/// The next request with its whole body, or `None` if the other side closes.
async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> Option<String> {
    let mut received = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let length = stream.read(&mut buffer).await.unwrap_or(0);
        if length == 0 {
            return None;
        }
        received.extend_from_slice(&buffer[..length]);
        let text = String::from_utf8_lossy(&received).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let declared = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "));
        if body.len() >= declared.map_or(0, |length| length.parse().unwrap()) {
            return Some(text);
        }
    }
}

async fn answer(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    parts_for: impl Fn(&str) -> Vec<String>,
    requests: &Mutex<Vec<String>>,
) {
    while let Some(request) = read_request(&mut stream).await {
        let parts = parts_for(&request);
        requests.lock().unwrap().push(request);
        for part in &parts {
            if stream.write_all(part.as_bytes()).await.is_err() {
                break;
            }
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if !parts[0].contains(KEEP_OPEN) {
            break;
        }
    }
    let _ = stream.shutdown().await;
}

/// A resolver that gives each answer once, and repeats the last one.
pub(super) fn answers(list: Vec<Vec<SocketAddr>>) -> (Lookup, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let lookup: Lookup = Arc::new(move |_| {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        let answer = list[call.min(list.len() - 1)].clone();
        Box::pin(async move { Ok(answer) })
    });
    (lookup, count)
}

pub fn limits() -> NetworkLimits {
    NetworkLimits {
        connect: Duration::from_secs(5),
        silence: Duration::from_secs(5),
        total: Duration::from_secs(5),
        answer: 1000,
    }
}

pub(super) fn exit_with(lookup: Lookup, server: &Server, limits: NetworkLimits) -> Exit {
    let keys = MemoryKeys::default();
    for (provider, host) in PROVIDERS {
        let key = Secret::parse("INVENTED-KEY".into()).unwrap();
        keys.set(provider, &Host::parse(host).unwrap(), key)
            .unwrap();
    }
    exit_with_keys(keys, lookup, server, limits)
}

fn exit_with_keys(
    keys: MemoryKeys,
    lookup: Lookup,
    server: &Server,
    limits: NetworkLimits,
) -> Exit {
    let accepts = |ip: IpAddr| ip.to_string() == PUBLIC;
    let resolver = PublicOnly { lookup, accepts };
    Exit::build(Arc::new(keys), limits, resolver, |client| {
        client.tls_certs_only([server.certificate.clone()])
    })
    .unwrap()
}

pub fn exit_to(server: &Server, limits: NetworkLimits) -> Exit {
    exit_with(answers(vec![vec![server.address]]).0, server, limits)
}

pub fn exit_without_keys(server: &Server) -> Exit {
    let lookup = answers(vec![vec![server.address]]).0;
    exit_with_keys(MemoryKeys::default(), lookup, server, limits())
}

/// A server like the one of the local models: without TLS, and with an answer for each path.
pub struct LocalServer {
    pub address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
}

impl LocalServer {
    pub async fn start(answers: Vec<(&'static str, Vec<String>)>) -> Self {
        let listener = TcpListener::bind((PUBLIC, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let received = requests.clone();
        let answers = Arc::new(answers);
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (answers, received) = (answers.clone(), received.clone());
                tokio::spawn(async move {
                    let parts_for = |request: &str| {
                        let path = request.split(' ').nth(1).unwrap();
                        let found = answers.iter().find(|(known, _)| *known == path);
                        found.expect("a known path").1.clone()
                    };
                    answer(stream, parts_for, &received).await;
                });
            }
        });
        Self { address, requests }
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

/// An exit whose local models are at this address. It has a key, that must not go there.
pub fn exit_to_local(address: SocketAddr) -> Exit {
    let keys = MemoryKeys::default();
    let key = Secret::parse("INVENTED-KEY".into()).unwrap();
    keys.set("ollama", &Host::parse(HOST).unwrap(), key)
        .unwrap();
    let mut exit = Exit::new(Arc::new(keys), limits()).unwrap();
    exit.local = Local::at(address, 1_000_000).unwrap();
    exit
}
