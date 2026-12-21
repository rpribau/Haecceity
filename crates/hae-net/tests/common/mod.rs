//! Shared helpers. Most rule tests run on the fixture web (`hae-fixture-web`, WE4). This raw HTTP/1.1
//! loopback server stays only for what the fixture lacks: a POST body echo, raw (non-zlib) deflate, a 10 MiB
//! feed, a long page that merely mentions "captcha". A TLS ClientHello is answered by closing the connection.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_net::{DomainList, Net, NetConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub target: String,
    /// Lower-case names, in wire order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

pub enum Body {
    Full(Vec<u8>),
    /// Chunked, never ends.
    Endless,
    /// One byte per interval.
    Drip(Vec<u8>, Duration),
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

pub fn reply(status: u16, headers: &[(&str, &str)], body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: Body::Full(body.into()),
    }
}

pub fn html(text: &str) -> Reply {
    reply(
        200,
        &[("content-type", "text/html; charset=utf-8")],
        format!("<html><body><p>{text}</p></body></html>"),
    )
}

pub type Handler = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;

pub struct Server {
    pub addr: SocketAddr,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    pub async fn start(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (h, log) = (handler.clone(), log.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, h, log).await;
                });
            }
        });
        Server { addr, seen }
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

async fn serve(
    mut sock: tokio::net::TcpStream,
    h: Handler,
    log: Arc<Mutex<Vec<Seen>>>,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        if buf.is_empty() && tmp[0] == 0x16 {
            return Ok(()); // TLS handshake: not served here
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 65536 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_owned();
    let target = first.next().unwrap_or("").to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let seen = Seen {
        method,
        target,
        headers,
        body,
    };
    log.lock().unwrap().push(seen.clone());
    let r = h(&seen);
    let mut out = format!("HTTP/1.1 {} X\r\nconnection: close\r\n", r.status);
    for (k, v) in &r.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    match r.body {
        Body::Full(b) => {
            if !r.headers.iter().any(|(k, _)| k == "content-length") {
                out.push_str(&format!("content-length: {}\r\n", b.len()));
            }
            out.push_str("\r\n");
            sock.write_all(out.as_bytes()).await?;
            sock.write_all(&b).await?;
        }
        Body::Endless => {
            out.push_str("transfer-encoding: chunked\r\n\r\n");
            sock.write_all(out.as_bytes()).await?;
            let chunk = format!("{:x}\r\n{}\r\n", 65536, "a".repeat(65536));
            loop {
                sock.write_all(chunk.as_bytes()).await?;
            }
        }
        Body::Drip(b, every) => {
            out.push_str(&format!("content-length: {}\r\n\r\n", b.len()));
            sock.write_all(out.as_bytes()).await?;
            for byte in b {
                sock.write_all(&[byte]).await?;
                tokio::time::sleep(every).await;
            }
        }
    }
    sock.flush().await
}

pub fn config(dir: &std::path::Path) -> NetConfig {
    NetConfig {
        allow: DomainList::default(),
        deny: DomainList::default(),
        cache_dir: dir.join("cache"),
        cache_max_bytes: 0,
        log_file: Some(dir.join("web").join("log.jsonl")),
        global_inflight: 16,
    }
}

/// A `Net` on the fixture web (WE4); robots gate off (WE2's rules have their own tests).
pub fn fixture_net(web: &hae_fixture_web::FixtureWeb, dir: &std::path::Path) -> Net {
    Net::for_tests_with(config(dir), web.resolver(), false)
}

/// A `Net` where each named host is served by one of these loopback servers, through the same
/// `FixtureResolver` contract as the fixture web (the names resolve to the public stand-in, which is
/// dialled to the server); robots gate off.
pub fn net(cfg: NetConfig, hosts: &[(&str, SocketAddr)]) -> Net {
    let addr = hosts.first().map(|(_, a)| *a).expect("one server");
    let names = hosts.iter().map(|(h, _)| h.to_string());
    Net::for_tests_with(
        cfg,
        hae_net::FixtureResolver::new(names, addr, addr, b""),
        false,
    )
}
