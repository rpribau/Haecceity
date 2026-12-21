//! The request log (§1.6, S23 \[A19\]): the last 1,000 records in memory, and `log.jsonl` appended when a file is
//! configured (rotated at 4 MiB, one old file kept). Directory `0700`, files `0600`. Never logged: header values,
//! keys, cookies; a query parameter that is a source key or looks like a secret is written as `<key>`.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use url::Url;

const RING: usize = 1000;
const ROTATE_AT: u64 = 4 * 1024 * 1024;

/// One request (one hop of a redirect chain is one record).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LogEntry {
    /// UTC, `2026-12-12T17:02:11Z`.
    pub t: String,
    pub session: Option<String>,
    pub call: Option<String>,
    /// `fetch` or `crawl`.
    pub role: &'static str,
    pub source: Option<String>,
    pub method: String,
    pub host: String,
    /// Path and query, secrets redacted, through `visible()`.
    pub path: String,
    pub status: Option<u16>,
    pub bytes: u64,
    pub ms: u64,
    /// `miss`, `fresh`, `revalidated`, `bypass`.
    pub cache: &'static str,
    /// `allow`, `api_docs`, `exempt`, `disallow`, `unchecked`.
    pub robots: &'static str,
    /// `ok`, `not_modified`, `robots`, `signals`, `blocked`, `rate_limited`, `refused`, `redirected`, `timeout`,
    /// `too_large`, `http_error`, `error`.
    pub outcome: &'static str,
}

#[derive(Debug, Default)]
pub struct RequestLog {
    ring: Mutex<VecDeque<LogEntry>>,
    file: Option<PathBuf>,
}

impl RequestLog {
    /// `file` is created `0600` in a `0700` directory when the first record is written.
    pub fn new(file: Option<PathBuf>) -> RequestLog {
        RequestLog {
            ring: Mutex::default(),
            file,
        }
    }

    /// Oldest first.
    pub fn recent(&self) -> Vec<LogEntry> {
        self.ring
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// One `GET` made outside `Net` (WE14: the `remote-index` client of a loopback server, which `Net` refuses by
    /// design), recorded like any other so the log and the call's request count are complete. The path is redacted
    /// as `Net`'s own records are; `outcome` is one of [`LogEntry::outcome`]'s words.
    #[allow(clippy::too_many_arguments)]
    pub fn record_outside(
        &self,
        call: Option<&crate::CallId>,
        source: &str,
        url: &Url,
        status: Option<u16>,
        bytes: u64,
        ms: u64,
        outcome: &'static str,
    ) {
        let visible = hae_protocol::text::visible;
        self.push(LogEntry {
            t: now_utc(),
            session: call.map(|c| visible(&c.session)),
            call: call.map(|c| visible(&c.call)),
            role: "fetch",
            source: Some(visible(source)),
            method: "GET".into(),
            host: visible(url.host_str().unwrap_or_default()),
            path: redacted_path(url, None),
            status,
            bytes,
            ms,
            cache: "bypass",
            robots: "unchecked",
            outcome,
        });
    }

    pub(crate) fn push(&self, entry: LogEntry) {
        if let Some(path) = &self.file
            && let Err(e) = append(path, &entry)
        {
            tracing::warn!("web request log {}: {e}", path.display());
        }
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        if ring.len() == RING {
            ring.pop_front();
        }
        ring.push_back(entry);
    }
}

fn append(path: &Path, entry: &LogEntry) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        private_dir(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= ROTATE_AT) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        std::fs::rename(path, &old)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let mut line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    line.push('\n');
    f.write_all(line.as_bytes())
}

/// Create `dir` (and parents) and set it `0700`.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// Query parameter names whose values are never written.
fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "passwd",
        "auth",
        "sig",
        "signature",
        "session",
        "cookie",
        "credential",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// Path and query for the log: `key_param` and secret-looking parameters become `<key>`, then `visible()`.
pub(crate) fn redacted_path(url: &Url, key_param: Option<&str>) -> String {
    let mut out = url.path().to_owned();
    if url.query().is_some() {
        let parts: Vec<String> = url
            .query_pairs()
            .map(|(k, v)| {
                let hide = key_param.is_some_and(|p| p == k) || secret_name(&k);
                let v = if hide { "<key>".into() } else { v.into_owned() };
                let mut s = url::form_urlencoded::Serializer::new(String::new());
                s.append_pair(&k, &v);
                s.finish().replace("%3Ckey%3E", "<key>")
            })
            .collect();
        out.push('?');
        out.push_str(&parts.join("&"));
    }
    hae_protocol::text::visible(&out)
}

/// `2026-12-12T17:02:11Z`.
pub(crate) fn now_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_outside_net_is_recorded_redacted() {
        let log = RequestLog::new(None);
        let call = crate::CallId {
            session: "s1".into(),
            call: "c1".into(),
        };
        let u = Url::parse("http://127.0.0.1:7878/v1/search?q=rust&token=abc").unwrap();
        log.record_outside(Some(&call), "remote-index", &u, Some(200), 42, 3, "ok");
        let e = &log.recent()[0];
        assert_eq!(e.call.as_deref(), Some("c1"));
        assert_eq!(e.session.as_deref(), Some("s1"));
        assert_eq!(e.host, "127.0.0.1");
        assert_eq!(e.path, "/v1/search?q=rust&token=<key>");
        assert_eq!((e.status, e.bytes, e.outcome), (Some(200), 42, "ok"));
    }

    #[test]
    fn secrets_never_reach_the_path() {
        let u = Url::parse(
            "https://h.example.com/a%0Ab?q=rust&api_key=SEKRET&access_token=T0K&k=v&mykey=X",
        )
        .unwrap();
        let p = redacted_path(&u, Some("k"));
        assert_eq!(
            p,
            "/a%0Ab?q=rust&api_key=<key>&access_token=<key>&k=<key>&mykey=<key>"
        );
    }
}
