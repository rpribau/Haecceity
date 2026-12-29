//! The loopback listener (TLS and plain on one port), virtual hosts by `Host`, and the request recorder.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures::StreamExt;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use tokio_rustls::rustls::sign::CertifiedKey;

use crate::hosts;
use crate::reply::{Body, Req};

pub(crate) const LEAF_PEM: &[u8] =
    include_bytes!("../../hae-tools/tests/fixtures/tls-fixture-web.pem");
const LEAF_KEY: &[u8] = include_bytes!("../../hae-tools/tests/fixtures/tls-fixture-web.key");
pub(crate) const ROOT_PEM: &[u8] = include_bytes!("../../hae-tools/tests/fixtures/tls-root.pem");

/// The host that has no TLS: a handshake naming it fails, so only plain `http` reaches it.
pub(crate) const PLAIN_ONLY: &str = "plain.fixture.test";

/// What the recorder keeps of a request body.
const MAX_BODY: usize = 4096;

/// One request as received.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub host: String,
    pub https: bool,
    /// The SNI name of the TLS handshake (`None` over plain http).
    pub sni: Option<String>,
    pub method: String,
    /// Path and query as sent.
    pub target: String,
    pub headers: Vec<(String, String)>,
    /// The first [`MAX_BODY`] bytes of the body.
    pub body: Vec<u8>,
    /// On the tokio clock, so paused-clock tests can measure intervals.
    pub at: tokio::time::Instant,
}

impl Recorded {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) type Log = Arc<Mutex<Vec<Recorded>>>;

#[derive(Debug)]
struct Sni(Arc<CertifiedKey>);

impl ResolvesServerCert for Sni {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        (hello.server_name() != Some(PLAIN_ONLY)).then(|| self.0.clone())
    }
}

fn acceptor() -> TlsAcceptor {
    let certs = CertificateDer::pem_slice_iter(LEAF_PEM)
        .collect::<Result<Vec<_>, _>>()
        .expect("fixture leaf");
    let key = PrivateKeyDer::from_pem_slice(LEAF_KEY).expect("fixture key");
    let provider = tokio_rustls::rustls::crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider()));
    let signing = provider
        .key_provider
        .load_private_key(key)
        .expect("fixture key type");
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Sni(Arc::new(CertifiedKey::new(certs, signing)))));
    TlsAcceptor::from(Arc::new(config))
}

/// Binds one loopback listener that speaks TLS or plain HTTP, whichever the client starts with (a TLS
/// ClientHello begins with byte 0x16), and serves until the returned set is dropped.
pub(crate) async fn start(log: Log) -> (SocketAddr, JoinSet<()>) {
    start_as(log, None).await
}

/// `start`, with every request answered as if it named `only` (MC1's `--registry`: a request to
/// `http://127.0.0.1:<port>` names no virtual host).
pub(crate) async fn start_as(log: Log, only: Option<&'static str>) -> (SocketAddr, JoinSet<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let acceptor = acceptor();
    let mut tasks = JoinSet::new();
    tasks.spawn(async move {
        let mut conns = JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let (acceptor, log) = (acceptor.clone(), log.clone());
            conns.spawn(async move {
                let mut first = [0u8; 1];
                if !matches!(stream.peek(&mut first).await, Ok(1)) {
                    return;
                }
                if first[0] != 0x16 {
                    return serve(TokioIo::new(stream), false, None, log, only).await;
                }
                let Ok(stream) = acceptor.accept(stream).await else {
                    return;
                };
                let sni = stream.get_ref().1.server_name().map(str::to_string);
                serve(TokioIo::new(stream), true, sni, log, only).await;
            });
        }
    });
    (addr, tasks)
}

async fn serve<S>(
    io: TokioIo<S>,
    https: bool,
    sni: Option<String>,
    log: Log,
    only: Option<&'static str>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let svc = service_fn(move |req: hyper::Request<Incoming>| {
        let (sni, log) = (sni.clone(), log.clone());
        async move { Ok::<_, Infallible>(answer(req, https, sni, &log, only).await) }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(io, svc)
        .await;
}

async fn answer(
    mut req: hyper::Request<Incoming>,
    https: bool,
    sni: Option<String>,
    log: &Log,
    only: Option<&'static str>,
) -> hyper::Response<UnsyncBoxBody<Bytes, Infallible>> {
    let headers: Vec<(String, String)> = req
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let host = req
        .headers()
        .get(hyper::header::HOST)
        .and_then(|h| h.to_str().ok())
        .or(req.uri().host())
        .unwrap_or("");
    let host = only.map_or_else(
        || host.split(':').next().unwrap_or("").to_ascii_lowercase(),
        str::to_owned,
    );
    let target = req
        .uri()
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_string();
    let at = tokio::time::Instant::now();
    let mut body = Vec::new();
    while body.len() < MAX_BODY
        && let Some(Ok(frame)) = req.body_mut().frame().await
    {
        body.extend_from_slice(frame.data_ref().map_or(&[], |d| d));
    }
    body.truncate(MAX_BODY);
    log.lock().unwrap().push(Recorded {
        host: host.clone(),
        https,
        sni,
        method: req.method().as_str().to_string(),
        target: target.clone(),
        headers: headers.clone(),
        body,
        at,
    });
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target, None),
    };
    let r = Req {
        host,
        https,
        method: req.method().as_str().to_string(),
        path,
        query,
        headers,
    };
    let reply = hosts::route(&r);
    if let Some(d) = reply.delay {
        tokio::time::sleep(d).await;
    }
    let body = match reply.body {
        Body::Full(b) => Full::new(b).boxed_unsync(),
        Body::Stream(s) => {
            StreamBody::new(s.map(|b| Ok::<_, Infallible>(Frame::data(b)))).boxed_unsync()
        }
    };
    let mut resp = hyper::Response::new(body);
    *resp.status_mut() = hyper::StatusCode::from_u16(reply.status).unwrap_or(hyper::StatusCode::OK);
    for (k, v) in reply.headers {
        if let (Ok(k), Ok(v)) = (
            hyper::header::HeaderName::from_bytes(k.as_bytes()),
            hyper::header::HeaderValue::from_str(&v),
        ) {
            resp.headers_mut().append(k, v);
        }
    }
    resp
}
