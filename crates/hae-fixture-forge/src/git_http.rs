//! Git over HTTP(S) for the Gitea flavour: `git http-backend` run as a CGI child (git's own
//! documentation, `git help http-backend`, "ENVIRONMENT"). The route has authenticated the
//! request before this runs, so `REMOTE_USER` is set: `http-backend` serves `git-receive-pack`
//! only to an authenticated user unless the repository sets `http.receivepack`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use tokio::io::AsyncWriteExt;

/// The `git-http-backend` program in `git --exec-path`. Panics, naming the path it looked in,
/// when it is not there: a test that needs it fails, it does not skip.
pub fn git_http_backend() -> PathBuf {
    static FOUND: OnceLock<PathBuf> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let out = std::process::Command::new("git")
                .arg("--exec-path")
                .output()
                .expect("run `git --exec-path`");
            let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            let backend = dir.join("git-http-backend");
            assert!(
                backend.is_file(),
                "git http-backend not found: looked for {}",
                backend.display()
            );
            backend
        })
        .clone()
}

/// Runs `git http-backend` over `root` for this request as `login`, and turns its CGI answer
/// into the response.
pub(crate) async fn run(
    root: &Path,
    login: &str,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: Vec<u8>,
) -> Response {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    let mut cmd = tokio::process::Command::new(git_http_backend());
    // A clean environment: never the person's git config, only what the CGI contract names.
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", method.as_str())
        .env("PATH_INFO", uri.path())
        .env("QUERY_STRING", uri.query().unwrap_or(""))
        .env("CONTENT_TYPE", get("content-type"))
        .env("CONTENT_LENGTH", body.len().to_string())
        .env("REMOTE_USER", login)
        .env("REMOTE_ADDR", "127.0.0.1");
    for (var, name) in [
        ("HTTP_CONTENT_ENCODING", "content-encoding"),
        ("GIT_PROTOCOL", "git-protocol"),
    ] {
        let value = get(name);
        if !value.is_empty() {
            cmd.env(var, value);
        }
    }
    let spawned = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return failed(&format!("git http-backend: {e}")),
    };
    let mut stdin = child.stdin.take().expect("piped stdin");
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(&body).await;
    });
    let out = match child.wait_with_output().await {
        Ok(out) => out,
        Err(e) => return failed(&format!("git http-backend: {e}")),
    };
    let _ = writer.await;
    cgi_response(&out.stdout).unwrap_or_else(|| failed(&String::from_utf8_lossy(&out.stderr)))
}

fn failed(text: &str) -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, text.to_owned()).into_response()
}

/// A CGI answer: header lines (`Status: 403 Forbidden` sets the status), a blank line, the body.
fn cgi_response(out: &[u8]) -> Option<Response> {
    let (end, gap) = match out.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(at) => (at, 4),
        None => (out.windows(2).position(|w| w == b"\n\n")?, 2),
    };
    let head = std::str::from_utf8(&out[..end]).ok()?;
    let mut response = out[end + gap..].to_vec().into_response();
    for line in head.lines() {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("status") {
            let code = value.split_whitespace().next()?.parse().ok()?;
            *response.status_mut() = StatusCode::from_u16(code).ok()?;
        } else if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.trim().as_bytes()),
            HeaderValue::from_str(value),
        ) {
            response.headers_mut().insert(n, v);
        }
    }
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgi_headers_and_status() {
        let r =
            cgi_response(b"Status: 403 Forbidden\r\nContent-Type: text/plain\r\n\r\nno").unwrap();
        assert_eq!(r.status(), 403);
        assert_eq!(r.headers()["content-type"], "text/plain");
        let r = cgi_response(b"Content-Type: x\n\nbody").unwrap();
        assert_eq!(r.status(), 200);
        assert!(cgi_response(b"no blank line").is_none());
    }
}
