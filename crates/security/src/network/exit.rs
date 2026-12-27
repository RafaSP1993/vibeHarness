#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "this is the only exit"
)]

use std::error::Error;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use std::{fmt, io};

use domain::Host;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode, redirect, retry};
use zeroize::Zeroizing;

use super::address::{Blocked, check_url, is_public};
use crate::{KeyError, KeyStore, Secret};

/// Why a request leaves the computer.
#[derive(Clone, Debug)]
pub enum Purpose {
    /// A call to a model provider. It carries its key, and only if the address is the saved one.
    Provider { id: String, auth: Auth },
    /// A tool. It never carries a key.
    Tool { approved_host: Host },
}

/// How a provider expects its key.
#[derive(Clone, Copy, Debug)]
pub enum Auth {
    /// `Authorization: Bearer <key>`
    Bearer,
    /// `<name>: <key>`, with the name in lowercase.
    Header(&'static str),
}

pub struct Request {
    pub purpose: Purpose,
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct NetworkLimits {
    pub connect: Duration,
    /// Without receiving anything, also while the request is sent.
    pub silence: Duration,
    /// For the whole request and its answer.
    pub total: Duration,
    /// Bytes of an answer.
    pub answer: u64,
}

impl Default for NetworkLimits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            silence: Duration::from_secs(120),
            total: Duration::from_secs(15 * 60),
            answer: 20 * 1024 * 1024,
        }
    }
}

/// Without details of the address, which may hold private data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NetworkError {
    #[error(transparent)]
    Blocked(#[from] Blocked),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error("a header is not valid")]
    Header,
    #[error("the server took too long")]
    Timeout,
    #[error("the answer is too large")]
    TooLarge,
    /// Also when its certificate is not valid.
    #[error("cannot connect to the server")]
    Unreachable,
    #[error("the connection failed")]
    Failed,
}

/// The answer to a request, received little by little.
pub struct Response {
    inner: reqwest::Response,
    left: u64,
    cut: bool,
}

impl fmt::Debug for Response {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Response({})", self.status())
    }
}

impl Response {
    pub fn status(&self) -> StatusCode {
        self.inner.status()
    }

    pub fn headers(&self) -> &HeaderMap {
        self.inner.headers()
    }

    /// The next piece, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, NetworkError> {
        if self.cut {
            return Err(NetworkError::TooLarge);
        }
        let Some(chunk) = self.inner.chunk().await.map_err(|error| explain(&error))? else {
            return Ok(None);
        };
        match self.left.checked_sub(chunk.len() as u64) {
            Some(left) => self.left = left,
            None => {
                self.cut = true;
                return Err(NetworkError::TooLarge);
            }
        }
        Ok(Some(chunk.into()))
    }

    /// The whole body.
    pub async fn bytes(mut self) -> Result<Vec<u8>, NetworkError> {
        let mut body = Vec::new();
        while let Some(chunk) = self.chunk().await? {
            body.extend(chunk);
        }
        Ok(body)
    }
}

type Lookup = Arc<dyn Fn(String) -> Found + Send + Sync>;
type Found = Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send>>;

/// Sends every request of the app.
pub struct Exit {
    /// Separate from the one of providers, so that a tool never shares a connection with a key.
    tools: reqwest::Client,
    providers: reqwest::Client,
    keys: Arc<dyn KeyStore>,
    limits: NetworkLimits,
}

impl Exit {
    pub fn new(keys: Arc<dyn KeyStore>, limits: NetworkLimits) -> Result<Self, NetworkError> {
        Self::build(keys, limits, PublicOnly::system(), |client| client)
    }

    fn build(
        keys: Arc<dyn KeyStore>,
        limits: NetworkLimits,
        resolver: PublicOnly,
        certificates: impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder,
    ) -> Result<Self, NetworkError> {
        let resolver = Arc::new(resolver);
        let client = || {
            let client = reqwest::Client::builder()
                .https_only(true)
                .redirect(redirect::Policy::none())
                .retry(retry::never())
                .no_proxy()
                .referer(false)
                .dns_resolver(resolver.clone())
                .connect_timeout(limits.connect)
                .read_timeout(limits.silence)
                .timeout(limits.total);
            certificates(client)
                .build()
                .map_err(|_| NetworkError::Failed)
        };
        Ok(Self {
            tools: client()?,
            providers: client()?,
            keys,
            limits,
        })
    }

    /// Sends a request. It never follows a redirect: the caller sees it as it is.
    pub async fn send(&self, request: Request) -> Result<Response, NetworkError> {
        let (url, host) = check_url(&request.url)?;
        let mut headers = request.headers;
        if RESERVED.iter().any(|name| headers.contains_key(*name)) {
            return Err(NetworkError::Header);
        }
        let client = match &request.purpose {
            Purpose::Provider { id, auth } => {
                let (name, value) = auth.header(&self.keys.get(id, &host)?)?;
                headers.insert(name, value);
                &self.providers
            }
            Purpose::Tool { approved_host } if *approved_host != host => {
                return Err(Blocked::NotApproved.into());
            }
            Purpose::Tool { .. } => &self.tools,
        };
        let inner = client
            .request(request.method, url)
            .headers(headers)
            .body(request.body)
            .send()
            .await
            .map_err(|error| explain(&error))?;
        Ok(Response {
            inner,
            left: self.limits.answer,
            cut: false,
        })
    }
}

/// Headers that only this module or the library set. Those about the connection could make a
/// server read the next request as part of this one.
const RESERVED: [&str; 13] = [
    "authorization",
    "connection",
    "content-length",
    "cookie",
    "expect",
    "host",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

impl Auth {
    fn header(self, key: &Secret) -> Result<(HeaderName, HeaderValue), NetworkError> {
        let (name, value) = match self {
            Auth::Bearer => {
                let value = Zeroizing::new(format!("Bearer {}", key.expose()));
                (AUTHORIZATION, HeaderValue::from_str(&value))
            }
            Auth::Header(name) => (
                HeaderName::from_bytes(name.as_bytes()).map_err(|_| NetworkError::Header)?,
                HeaderValue::from_str(key.expose()),
            ),
        };
        let mut value = value.map_err(|_| NetworkError::Header)?;
        // Hides it if the library prints the headers.
        value.set_sensitive(true);
        Ok((name, value))
    }
}

/// Resolves names, and refuses those that lead to an internal address.
/// The connection uses the addresses it returns, without asking again.
struct PublicOnly {
    lookup: Lookup,
    accepts: fn(IpAddr) -> bool,
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let found = (self.lookup)(name.as_str().into());
        let accepts = self.accepts;
        Box::pin(async move {
            let addresses = found.await?;
            // One internal address is enough: an honest name does not mix them.
            if addresses.iter().all(|address| accepts(address.ip())) {
                Ok(Box::new(addresses.into_iter()) as Addrs)
            } else {
                Err(Refused.into())
            }
        })
    }
}

impl PublicOnly {
    /// The names of the system, only with public addresses.
    fn system() -> Self {
        Self {
            lookup: Arc::new(|name| {
                Box::pin(async move { Ok(tokio::net::lookup_host((name, 0)).await?.collect()) })
            }),
            accepts: is_public,
        }
    }
}

/// Crosses the library, to be recognized in `explain`.
#[derive(Debug)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("internal address")
    }
}

impl Error for Refused {}

/// Keeps only the kind of error: the original one holds the address.
fn explain(error: &reqwest::Error) -> NetworkError {
    let mut source = error.source();
    while let Some(cause) = source {
        if cause.is::<Refused>() {
            return Blocked::InternalAddress.into();
        }
        source = cause.source();
    }
    if error.is_timeout() {
        NetworkError::Timeout
    } else if error.is_connect() {
        NetworkError::Unreachable
    } else {
        NetworkError::Failed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsAcceptor;
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::crypto::aws_lc_rs;
    use tokio_rustls::rustls::pki_types::PrivateKeyDer;
    use tokio_rustls::server::TlsStream;

    use super::*;
    use crate::MemoryKeys;

    const HOST: &str = "api.example.com";
    /// The tests treat this one as public, and the rest of `127.0.0.0/8` as internal.
    const PUBLIC: &str = "127.0.0.1";
    const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";

    const KEEP_OPEN: &str = "connection: keep-alive";

    struct Server {
        address: SocketAddr,
        certificate: reqwest::Certificate,
        requests: Arc<Mutex<Vec<String>>>,
        connections: Arc<AtomicUsize>,
    }

    impl Server {
        /// Answers every request with `parts`, waiting a little between them.
        async fn start(ip: &str, parts: Vec<String>) -> Self {
            let listener = TcpListener::bind((ip, 0)).await.unwrap();
            let address = listener.local_addr().unwrap();
            let signed = rcgen::generate_simple_self_signed([HOST.to_owned()]).unwrap();
            let der = signed.cert.der().clone();
            let key = PrivateKeyDer::Pkcs8(signed.signing_key.serialize_der().into());
            let config =
                ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(vec![der.clone()], key)
                    .unwrap();
            let acceptor = TlsAcceptor::from(Arc::new(config));
            let requests = Arc::new(Mutex::new(Vec::new()));
            let connections = Arc::new(AtomicUsize::new(0));
            let server = Self {
                address,
                certificate: reqwest::Certificate::from_der(&der).unwrap(),
                requests: requests.clone(),
                connections: connections.clone(),
            };
            tokio::spawn(async move {
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    connections.fetch_add(1, Ordering::SeqCst);
                    let handshake = acceptor.accept(stream);
                    let (parts, requests) = (parts.clone(), requests.clone());
                    tokio::spawn(async move {
                        if let Ok(stream) = handshake.await {
                            answer(stream, &parts, &requests).await;
                        }
                    });
                }
            });
            server
        }

        fn connections(&self) -> usize {
            self.connections.load(Ordering::SeqCst)
        }

        fn last_request(&self) -> String {
            self.requests.lock().unwrap().last().unwrap().clone()
        }
    }

    async fn answer(
        mut stream: TlsStream<TcpStream>,
        parts: &[String],
        requests: &Mutex<Vec<String>>,
    ) {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let length = stream.read(&mut buffer).await.unwrap_or(0);
            if length == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&buffer[..length]).into_owned();
            requests.lock().unwrap().push(text);
            for part in parts {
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
    fn answers(list: Vec<Vec<SocketAddr>>) -> (Lookup, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let lookup: Lookup = Arc::new(move |_| {
            let call = calls.fetch_add(1, Ordering::SeqCst);
            let answer = list[call.min(list.len() - 1)].clone();
            Box::pin(async move { Ok(answer) })
        });
        (lookup, count)
    }

    fn limits() -> NetworkLimits {
        NetworkLimits {
            connect: Duration::from_secs(5),
            silence: Duration::from_secs(5),
            total: Duration::from_secs(5),
            answer: 1000,
        }
    }

    fn exit_with(lookup: Lookup, server: &Server, limits: NetworkLimits) -> Exit {
        let host = Host::parse(HOST).unwrap();
        let keys = MemoryKeys::default();
        let key = Secret::parse("INVENTED-KEY".into()).unwrap();
        keys.set("example", &host, key).unwrap();
        let accepts = |ip: IpAddr| ip.to_string() == PUBLIC;
        let resolver = PublicOnly { lookup, accepts };
        Exit::build(Arc::new(keys), limits, resolver, |client| {
            client.tls_certs_only([server.certificate.clone()])
        })
        .unwrap()
    }

    fn exit_to(server: &Server, limits: NetworkLimits) -> Exit {
        exit_with(answers(vec![vec![server.address]]).0, server, limits)
    }

    fn tool(url: &str) -> Request {
        Request {
            purpose: Purpose::Tool {
                approved_host: Host::parse(HOST).unwrap(),
            },
            method: Method::GET,
            url: url.into(),
            headers: HeaderMap::new(),
            body: vec![],
        }
    }

    fn provider(url: &str, auth: Auth) -> Request {
        Request {
            purpose: Purpose::Provider {
                id: "example".into(),
                auth,
            },
            method: Method::POST,
            body: b"{}".to_vec(),
            ..tool(url)
        }
    }

    const URL: &str = "https://api.example.com/v1/chat?q=INVENTED";

    #[tokio::test]
    async fn it_sends_and_receives() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let exit = exit_to(&server, limits());
        let mut request = tool(URL);
        request
            .headers
            .insert("x-example", HeaderValue::from_static("1"));
        let response = exit.send(request).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-length"], "2");
        assert_eq!(response.bytes().await.unwrap(), b"ok");
        let sent = server.last_request();
        assert!(sent.starts_with("GET /v1/chat?q=INVENTED HTTP/1.1\r\n"));
        assert!(sent.contains("x-example: 1\r\n"));
        assert!(sent.contains("host: api.example.com\r\n"), "{sent}");
    }

    #[tokio::test]
    async fn the_checked_ip_is_the_one_used() {
        let public = Server::start(PUBLIC, vec![OK.into()]).await;
        let internal = Server::start("127.0.0.2", vec![OK.into()]).await;
        let (lookup, count) = answers(vec![vec![public.address], vec![internal.address]]);
        let exit = exit_with(lookup, &public, limits());

        exit.send(tool(URL)).await.unwrap().bytes().await.unwrap();
        assert_eq!((public.connections(), count.load(Ordering::SeqCst)), (1, 1));

        let error = exit.send(tool(URL)).await.unwrap_err();
        assert_eq!(error, Blocked::InternalAddress.into());
        assert_eq!(internal.connections(), 0);
    }

    #[tokio::test]
    async fn one_internal_ip_refuses_the_name() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let internal = "127.0.0.2:443".parse().unwrap();
        for addresses in [
            vec![server.address, internal],
            vec![internal, server.address],
        ] {
            let exit = exit_with(answers(vec![addresses]).0, &server, limits());
            let error = exit.send(tool(URL)).await.unwrap_err();
            assert_eq!(error, Blocked::InternalAddress.into());
        }
        let exit = exit_with(answers(vec![vec![]]).0, &server, limits());
        let error = exit.send(tool(URL)).await.unwrap_err();
        assert_eq!(error, NetworkError::Unreachable);
        assert_eq!(server.connections(), 0);
    }

    #[tokio::test]
    async fn blocked_addresses_do_not_leave() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let exit = exit_to(&server, limits());
        for (url, expected) in [
            ("http://api.example.com/", Blocked::NotHttps),
            ("https://127.0.0.1/", Blocked::Host),
            ("https://other.example.com/", Blocked::NotApproved),
            ("https://example.com/", Blocked::NotApproved),
        ] {
            let error = exit.send(tool(url)).await.unwrap_err();
            assert_eq!(error, expected.into(), "{url}");
        }
        assert_eq!(server.connections(), 0);
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let other = Server::start(PUBLIC, vec![OK.into()]).await;
        let moved = "HTTP/1.1 302 Found\r\nlocation: https://api.example.com/other\r\n\
                     content-length: 0\r\nconnection: close\r\n\r\n";
        let server = Server::start(PUBLIC, vec![moved.into()]).await;
        let (lookup, _) = answers(vec![vec![server.address], vec![other.address]]);
        let exit = exit_with(lookup, &server, limits());
        let response = exit.send(tool(URL)).await.unwrap();
        assert_eq!(response.status(), 302);
        assert_eq!((server.connections(), other.connections()), (1, 0));
    }

    #[tokio::test]
    async fn a_large_answer_is_cut() {
        // One declares its size and the other does not.
        let declared = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: 1001\r\n\r\n{}",
            "x".repeat(1001)
        );
        let mut chunked = vec!["HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_owned()];
        chunked.extend(vec![format!("64\r\n{}\r\n", "x".repeat(100)); 11]);
        chunked.push("0\r\n\r\n".into());
        for parts in [vec![declared], chunked] {
            let server = Server::start(PUBLIC, parts).await;
            let mut response = exit_to(&server, limits()).send(tool(URL)).await.unwrap();
            let mut received = 0;
            let error = loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => received += chunk.len(),
                    Ok(None) => panic!("not cut"),
                    Err(error) => break error,
                }
            };
            assert_eq!(error, NetworkError::TooLarge);
            assert!(received <= 1000);
            assert_eq!(response.chunk().await, Err(NetworkError::TooLarge));
        }
        let exact = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: 1000\r\n\r\n{}",
            "x".repeat(1000)
        );
        let server = Server::start(PUBLIC, vec![exact]).await;
        let response = exit_to(&server, limits()).send(tool(URL)).await.unwrap();
        assert_eq!(response.bytes().await.unwrap().len(), 1000);
    }

    #[tokio::test]
    async fn a_slow_answer_ends() {
        let start = "HTTP/1.1 200 OK\r\ncontent-length: 900\r\n\r\n".to_owned();
        // It sends something every 20 ms, but would need 18 seconds.
        let drops = std::iter::once(start).chain(vec!["x".to_owned(); 900]);
        let server = Server::start(PUBLIC, drops.collect()).await;
        let short = Duration::from_millis(300);
        let total = NetworkLimits {
            total: short,
            ..limits()
        };
        let response = exit_to(&server, total).send(tool(URL)).await.unwrap();
        assert_eq!(response.bytes().await.unwrap_err(), NetworkError::Timeout);

        // It accepts the connection and never says anything.
        let listener = TcpListener::bind((PUBLIC, 0)).await.unwrap();
        let lookup = answers(vec![vec![listener.local_addr().unwrap()]]).0;
        let silence = NetworkLimits {
            connect: short,
            silence: short,
            ..limits()
        };
        let error = exit_with(lookup, &server, silence)
            .send(tool(URL))
            .await
            .unwrap_err();
        assert_eq!(error, NetworkError::Timeout);
    }

    #[tokio::test]
    async fn a_silent_answer_ends() {
        let start = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_owned();
        let server = Server::start(PUBLIC, vec![start, "1\r\nx\r\n".into()]).await;
        let silence = NetworkLimits {
            silence: Duration::from_millis(5),
            ..limits()
        };
        let result = exit_to(&server, silence).send(tool(URL)).await;
        let error = match result {
            Ok(response) => response.bytes().await.unwrap_err(),
            Err(error) => error,
        };
        assert_eq!(error, NetworkError::Timeout);
    }

    #[tokio::test]
    async fn an_unknown_certificate_is_refused() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let other = Server::start(PUBLIC, vec![OK.into()]).await;
        let exit = exit_with(answers(vec![vec![server.address]]).0, &other, limits());
        let error = exit.send(tool(URL)).await.unwrap_err();
        assert_eq!(error, NetworkError::Unreachable);
        assert!(server.requests.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_key_only_goes_to_its_provider() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let exit = exit_to(&server, limits());
        for (auth, header) in [
            (Auth::Bearer, "authorization: Bearer INVENTED-KEY\r\n"),
            (Auth::Header("x-api-key"), "x-api-key: INVENTED-KEY\r\n"),
        ] {
            exit.send(provider(URL, auth)).await.unwrap();
            assert!(server.last_request().contains(header));
        }

        exit.send(tool(URL)).await.unwrap();
        assert!(!server.last_request().contains("INVENTED-KEY"));

        let connections = server.connections();
        let url = "https://evil.example.net/";
        let error = exit.send(provider(url, Auth::Bearer)).await.unwrap_err();
        assert_eq!(error, KeyError::WrongHost.into());
        assert_eq!(server.connections(), connections);
    }

    #[tokio::test]
    async fn nobody_else_sets_the_sensitive_headers() {
        let server = Server::start(PUBLIC, vec![OK.into()]).await;
        let exit = exit_to(&server, limits());
        for name in [
            "authorization",
            "connection",
            "content-length",
            "cookie",
            "expect",
            "host",
            "keep-alive",
            "proxy-authorization",
            "proxy-connection",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
        ] {
            for mut request in [tool(URL), provider(URL, Auth::Header("x-api-key"))] {
                request
                    .headers
                    .insert(name, HeaderValue::from_static("INVENTED"));
                let error = exit.send(request).await.unwrap_err();
                assert_eq!(error, NetworkError::Header, "{name}");
            }
        }
        assert_eq!(server.connections(), 0);
    }

    #[tokio::test]
    async fn errors_show_no_address_details() {
        let server = Server::start(PUBLIC, vec!["INVENTED answer\r\n\r\n".into()]).await;
        let error = exit_to(&server, limits())
            .send(tool(URL))
            .await
            .unwrap_err();
        assert_eq!(error, NetworkError::Failed);
        for error in [
            error,
            Blocked::Host.into(),
            NetworkError::Unreachable,
            NetworkError::Timeout,
        ] {
            let text = format!("{error} {error:?}");
            assert!(!text.contains("INVENTED") && !text.contains("chat"));
        }
    }

    #[tokio::test]
    async fn tools_and_providers_do_not_share_connections() {
        let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n{KEEP_OPEN}\r\n\r\nok");
        let server = Server::start(PUBLIC, vec![answer]).await;
        let exit = exit_to(&server, limits());
        for (request, connections) in [
            (tool(URL), 1),
            (tool(URL), 1),
            (provider(URL, Auth::Bearer), 2),
            (tool(URL), 2),
        ] {
            exit.send(request).await.unwrap().bytes().await.unwrap();
            assert_eq!(server.connections(), connections);
            // Lets the connection return to its client.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[test]
    fn the_key_is_hidden_from_the_library() {
        let key = Secret::parse("INVENTED-KEY".into()).unwrap();
        for auth in [Auth::Bearer, Auth::Header("x-api-key")] {
            let (_, value) = auth.header(&key).unwrap();
            assert!(!format!("{value:?}").contains("INVENTED"));
        }
    }

    /// Runs another test in a process where the system asks for a proxy that does not exist.
    #[test]
    fn a_proxy_of_the_system_is_ignored() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args(["network::exit::tests::it_sends_and_receives", "--exact"]);
        for name in ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] {
            child.env(name, "http://127.0.0.1:1");
        }
        child.env_remove("no_proxy").env_remove("NO_PROXY");
        let output = child.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn the_real_exit_refuses_internal_addresses() {
        // An IP as a name is answered without asking any server.
        let error = PublicOnly::system()
            .resolve("127.0.0.1".parse().unwrap())
            .await
            .err()
            .unwrap();
        assert!(error.is::<Refused>());
        let exit = Exit::new(Arc::new(MemoryKeys::default()), NetworkLimits::default());
        assert!(exit.is_ok());
    }
}
