//! What a virtual host answers: a plain value the server turns into a hyper response.

use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use futures::Stream;

/// One request as a host handler sees it.
#[derive(Debug, Clone)]
pub struct Req {
    /// Lower-case, without a port.
    pub host: String,
    pub https: bool,
    pub method: String,
    /// Path only, percent-encoded as sent.
    pub path: String,
    /// Raw query, without `?`.
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
}

impl Req {
    /// The first value of query parameter `name`, decoded.
    pub fn param(&self, name: &str) -> Option<String> {
        let q = self.query.as_deref()?;
        url::form_urlencoded::parse(q.as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    }

    /// The first value of request header `name` (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub type ByteStream = Pin<Box<dyn Stream<Item = Bytes> + Send>>;

pub enum Body {
    Full(Bytes),
    Stream(ByteStream),
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// Wait this long (on the tokio clock) before sending the headers.
    pub delay: Option<Duration>,
}

impl Reply {
    pub fn new(status: u16, content_type: &str, body: impl Into<Bytes>) -> Reply {
        Reply {
            status,
            headers: vec![("content-type".into(), content_type.into())],
            body: Body::Full(body.into()),
            delay: None,
        }
    }

    pub fn html(body: impl Into<Bytes>) -> Reply {
        Reply::new(200, "text/html; charset=utf-8", body)
    }

    pub fn text(body: impl Into<Bytes>) -> Reply {
        Reply::new(200, "text/plain; charset=utf-8", body)
    }

    pub fn json(v: &serde_json::Value) -> Reply {
        Reply::new(200, "application/json", v.to_string())
    }

    pub fn xml(content_type: &str, body: impl Into<Bytes>) -> Reply {
        Reply::new(200, content_type, body)
    }

    pub fn status(status: u16) -> Reply {
        Reply::new(
            status,
            "text/plain; charset=utf-8",
            format!("status {status}\n"),
        )
    }

    pub fn not_found() -> Reply {
        Reply::new(
            404,
            "text/html; charset=utf-8",
            "<!doctype html><title>Not found</title><p>No such page.</p>",
        )
    }

    pub fn redirect(status: u16, location: &str) -> Reply {
        Reply::status(status).header("location", location)
    }

    pub fn stream(content_type: &str, s: ByteStream) -> Reply {
        Reply {
            body: Body::Stream(s),
            ..Reply::new(200, content_type, Bytes::new())
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn with_status(mut self, status: u16) -> Reply {
        self.status = status;
        self
    }

    pub fn delayed(mut self, d: Duration) -> Reply {
        self.delay = Some(d);
        self
    }
}

/// A minimal HTML page. `head` is extra markup for `<head>`.
pub fn page(title: &str, head: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n{head}</head>\n<body>\n{body}\n</body>\n</html>\n"
    )
}
