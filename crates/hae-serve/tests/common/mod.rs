#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use hae_protocol::wire::ProjectInfo;
use hae_serve::{Options, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub struct Running {
    pub server: Arc<Server>,
    pub port: u16,
    pub notices: Arc<Mutex<Vec<String>>>,
}

impl Running {
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn notices(&self) -> Vec<String> {
        self.notices.lock().unwrap().clone()
    }

    /// A paired token, through `POST /pair`.
    pub async fn token(&self) -> String {
        let link = self.server.new_link();
        let secret = link.split("#pair=").nth(1).unwrap().to_owned();
        let reply = self.pair(&secret).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
        body["token"].as_str().unwrap().to_owned()
    }

    pub async fn pair(&self, secret: &str) -> Reply {
        let body = serde_json::json!({ "secret": secret }).to_string();
        self.send(&format!(
            "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: same-origin\r\n\
             Content-Type: application/json\r\nUser-Agent: TestBrowser/1.0\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.host(),
            self.origin(),
            body.len()
        ))
        .await
    }

    /// `GET path` with the canonical Host and these extra header lines.
    pub async fn get(&self, path: &str, extra: &str) -> Reply {
        self.send(&format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\n{extra}Connection: close\r\n\r\n",
            self.host()
        ))
        .await
    }

    /// One raw HTTP/1.1 request; the reply read to the end.
    pub async fn send(&self, raw: &str) -> Reply {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", self.port))
            .await
            .unwrap();
        stream.write_all(raw.as_bytes()).await.unwrap();
        // One response: the head, then Content-Length bytes (or until close); never hangs.
        let mut bytes = Vec::new();
        let read = async {
            let mut chunk = [0u8; 8192];
            loop {
                if let Some(end) = find(&bytes, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok());
                    if length.is_some_and(|n| bytes.len() >= end + 4 + n) {
                        return;
                    }
                }
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                }
            }
        };
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), read).await;
        Reply::parse(&bytes)
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    fn parse(bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|l| l.split(' ').nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
            .collect();
        Self {
            status,
            headers,
            body: body.to_owned(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

pub fn options(port: u16) -> Options {
    Options {
        port,
        project: ProjectInfo {
            root: "/tmp/project".into(),
            name: "project".into(),
        },
        yolo_allowed: false,
        max_sessions: 4,
        version: "0.3.0".into(),
    }
}

/// A server on a free port of 127.0.0.1, serving until the test ends.
pub async fn start() -> Running {
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let notices: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = notices.clone();
    let server = Server::new(
        options(port),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
    );
    tokio::spawn(hae_serve::serve(listener, server.clone()));
    Running {
        server,
        port,
        notices,
    }
}
