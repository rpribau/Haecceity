//! `remote-index` (§3.13 "Client"; WE11): the user's own `hae-search` server at `web.server.url`. Only the user
//! config sets that URL (`hae_config::web::restrict_project` drops it from every project layer, and the core
//! keeps it only when it is `https` or loopback \[A18\]); this adapter talks to nothing else. One
//! `GET {server}/v1/search?q=&n=` with the key from `web.server.key_env`; the answer's passages (at most 2 × 700
//! characters per result) become the hit's body, so the engine frames, escapes and marks them like live text (S8)
//! and reads no page for them.
//!
//! A server on this machine (`hae-search serve --listen 127.0.0.1:7878`) is an address `Net` refuses by design
//! (SSRF), so a loopback server gets a client of its own, dialled only at that loopback address: no DNS, no proxy,
//! no redirects, no cookies, the declared user agent and the same deadline and size cap. Any other server goes
//! through `Net` like every source (SSRF, lists, robots, limits, log).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use hae_net::{Role, Url, identity};
use serde_json::Value;

use super::{Hit, Sent, SourceError, SourceQuery, cut, http_url, json, n_of, parse_date};
use crate::registry::{Registry, Source};

/// Passages per result and characters per passage the server may send (§4.4); more is cut here.
const PASSAGES: usize = 2;
const PASSAGE_CHARS: usize = 700;
/// 10 results × 2 passages × 700 characters with their fields fit many times over.
const MAX_ANSWER: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(6);

pub(crate) async fn query(
    reg: &Registry,
    net: &hae_net::Net,
    s: &Source,
    q: &SourceQuery,
) -> Result<Vec<Hit>, SourceError> {
    let server = reg
        .server
        .as_ref()
        .ok_or_else(|| SourceError::Skipped("web.server.url is not set".into()))?;
    let (spec, vars) = reg.pick(s, q)?;
    let body = match loopback(server) {
        Some(addr) => {
            let missing =
                || SourceError::Skipped("the query lacks a value this source needs".into());
            let raw = spec.url.render_url(&vars).ok_or_else(missing)?;
            let mut url = Url::parse(&raw)
                .map_err(|e| SourceError::Failed(format!("bad request url: {e}")))?;
            for (k, t) in &spec.query {
                let v = t.render(&vars, None).ok_or_else(missing)?;
                url.query_pairs_mut().append_pair(k, &v);
            }
            // Only the configured server itself: a request template naming another origin (a user source file of
            // kind `remote`) never gets the loopback client.
            if url.origin() != server.origin() {
                return Err(SourceError::Failed(format!(
                    "{}: the request is not addressed to web.server.url",
                    s.title
                )));
            }
            direct(reg, net, s, q, url, addr).await?
        }
        None => match reg.send(net, s, spec, &vars, q, None).await? {
            Sent::Ok(r) if json::looks_html(&r) => {
                return Err(json::broke(reg, s, "answered HTML where JSON was expected"));
            }
            Sent::Ok(r) => r.body.to_vec(),
            Sent::NotFound => return Err(SourceError::Failed("HTTP 404".into())),
        },
    };
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| SourceError::Failed(format!("{}: unreadable JSON ({e})", s.title)))?;
    let Some(items) = v.get("results").and_then(Value::as_array) else {
        return Err(json::broke(reg, s, "no item list at \"/results\""));
    };
    Ok(items
        .iter()
        .take(n_of(q) as usize)
        .filter_map(|it| hit(s, it))
        .collect())
}

/// The loopback address to dial when `server` is on this machine (`pub` for the MCP registry client, MC1).
pub fn loopback(server: &Url) -> Option<SocketAddr> {
    let port = server.port_or_known_default()?;
    let ip = match server.host()? {
        url::Host::Domain(d) if d.eq_ignore_ascii_case("localhost") => {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        }
        url::Host::Ipv4(ip) if ip.is_loopback() => IpAddr::V4(ip),
        url::Host::Ipv6(ip) if ip.is_loopback() => IpAddr::V6(ip),
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// The loopback request, recorded in `net`'s request log (WE14) so `/web log` and the call's request count see it.
async fn direct(
    reg: &Registry,
    net: &hae_net::Net,
    s: &Source,
    q: &SourceQuery,
    url: Url,
    addr: SocketAddr,
) -> Result<Vec<u8>, SourceError> {
    let started = std::time::Instant::now();
    let (status, bytes, outcome, result) = loopback_get(reg, s, &url, addr).await;
    net.log().record_outside(
        q.call.as_ref(),
        &s.id,
        &url,
        status,
        bytes,
        started.elapsed().as_millis() as u64,
        outcome,
    );
    result
}

type Answer = (Option<u16>, u64, &'static str, Result<Vec<u8>, SourceError>);

async fn loopback_get(reg: &Registry, s: &Source, url: &Url, addr: SocketAddr) -> Answer {
    let failed = |why: String| SourceError::Failed(format!("{}: {why}", s.title));
    let mut b = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(TIMEOUT)
        .user_agent(identity::user_agent(Role::Fetch));
    if let Some(host) = url.host_str() {
        // Pins the name to the one loopback address: the request can go nowhere else.
        b = b.resolve(host, addr);
    }
    let client = match b.build() {
        Ok(c) => c,
        Err(e) => return (None, 0, "error", Err(failed(e.to_string()))),
    };
    let mut req = client.get(url.clone());
    if let Some(key) = reg.key_value(s) {
        let Ok(mut v) = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")) else {
            let why = failed("the key is not a valid header value".into());
            return (None, 0, "refused", Err(why));
        };
        v.set_sensitive(true);
        req = req.header(reqwest::header::AUTHORIZATION, v);
    }
    let mut resp = match req.send().await {
        Ok(r) => r,
        Err(e) if e.is_timeout() => {
            return (
                None,
                0,
                "timeout",
                Err(failed("no answer within 6 s".into())),
            );
        }
        Err(_) => {
            let why = failed(format!("not answering at {addr}"));
            return (None, 0, "error", Err(why));
        }
    };
    let status = resp.status().as_u16();
    let refused = |outcome, why: String| (Some(status), 0, outcome, Err(failed(why)));
    match status {
        200 => {}
        401 | 403 => return refused("http_error", "the server refused the key".into()),
        429 => {
            let after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(60);
            return refused(
                "rate_limited",
                format!("rate-limited; try again after {after} s"),
            );
        }
        st => return refused("http_error", format!("HTTP {st}")),
    }
    let mut body = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) if body.len() + chunk.len() > MAX_ANSWER => {
                let n = (body.len() + chunk.len()) as u64;
                return (
                    Some(status),
                    n,
                    "too_large",
                    Err(failed("answer over 1 MiB".into())),
                );
            }
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(e) => {
                let n = body.len() as u64;
                return (Some(status), n, "error", Err(failed(e.to_string())));
            }
        }
    }
    (Some(status), body.len() as u64, "ok", Ok(body))
}

/// One `/v1/search` item → a `Hit`. Untrusted text: cut here, framed and marked by the engine. The server's
/// `licence` field is not used (\[A9\]: an attribution line comes from the registry, never from a response).
fn hit(s: &Source, it: &Value) -> Option<Hit> {
    let str_of = |k: &str| it.get(k).and_then(Value::as_str);
    let url = http_url(str_of("url")?)?;
    let passages: Vec<String> = it
        .get("passages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .map(|t| cut(t.trim(), PASSAGE_CHARS))
        .filter(|t| !t.is_empty())
        .take(PASSAGES)
        .collect();
    Some(Hit {
        source: s.id.clone(),
        title: str_of("title")
            .map(|t| cut(t.trim(), 300))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| url.to_string()),
        snippet: passages.first().cloned(),
        date: str_of("date").and_then(parse_date),
        also: Vec::new(),
        body: (!passages.is_empty()).then(|| passages.join("\n\n")),
        licence: s.licence.clone(),
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_only_for_this_machine() {
        let l = |s: &str| loopback(&Url::parse(s).unwrap());
        assert_eq!(
            l("http://127.0.0.1:7878"),
            Some("127.0.0.1:7878".parse().unwrap())
        );
        assert_eq!(
            l("http://localhost:7878/"),
            Some("127.0.0.1:7878".parse().unwrap())
        );
        assert_eq!(l("http://[::1]:9/"), Some("[::1]:9".parse().unwrap()));
        assert_eq!(
            l("https://127.0.0.2"),
            Some("127.0.0.2:443".parse().unwrap())
        );
        for other in [
            "https://search.example",
            "https://localhost.example",
            "http://10.0.0.1:7878",
            "http://192.168.1.2",
            "http://[::ffff:127.0.0.1]",
        ] {
            assert_eq!(l(other), None, "{other}");
        }
    }
}
