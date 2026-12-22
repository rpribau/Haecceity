//! A mock of the official MCP Registry's read API (0.3.1 MC1), host `mcp-registry.fixture.test`:
//! `GET /v0.1/servers?search=&version=latest&limit=` (a substring of the name, as the real one) and
//! `GET /v0.1/servers/{name}/versions/{version}`, in the shape of the live OpenAPI (`{servers: [{server, _meta}],
//! metadata: {count}}`, one `{server, _meta}` per version).
//!
//! The records: plain and secret-header remotes, a fixed header, a URL variable, packages only, deprecated and
//! deleted, and the hostile set. The searches `ratelimited`, `redirect` and `badjson` (and the gets of
//! `test.fixture/ratelimited`, `…/redirect`, `…/badjson`) answer a 429 with `Retry-After`, a 302 to another host
//! and invalid JSON; `test.fixture/huge` (2 MiB of description) is served by its get and by the search `huge`
//! only; `test.fixture/changing` answers another description on every read (`no-store`, so no cache keeps it).

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::reply::{Reply, Req};

pub const HOST: &str = "mcp-registry.fixture.test";

/// Bidi, ANSI and invisible characters, planted in every string of `test.fixture/bidi`.
pub const HOSTILE_TEXT: &str = "\u{202e}evil\u{202c} \u{1b}[31mred\u{1b}[0m \u{200b}zw";

static CHANGES: AtomicU64 = AtomicU64::new(0);

fn remote(url: &str, headers: Value) -> Value {
    json!({"type": "streamable-http", "url": url, "headers": headers})
}

fn server(name: &str, description: &str, remotes: Value) -> Value {
    json!({
        "$schema": "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json",
        "name": name, "description": description, "version": "1.0.0",
        "repository": {"url": format!("https://github.com/fixture/{}", name.rsplit('/').next().unwrap_or(name)), "source": "github"},
        "remotes": remotes,
    })
}

fn packages(name: &str) -> Value {
    json!({
        "name": name, "description": "Runs on your machine.", "version": "2.0.0",
        "packages": [{"registryType": "npm", "identifier": "@fixture/local", "version": "2.0.0",
            "transport": {"type": "stdio"}, "runtimeHint": "npx"}],
    })
}

/// Every record the mock serves by name (the huge one aside), with its status.
fn records() -> Vec<(Value, &'static str)> {
    let none = json!([]);
    let secret = json!([{"name": "Authorization", "value": "Bearer {api_key}", "isSecret": true,
        "isRequired": true, "description": "Your API key"}]);
    let h = HOSTILE_TEXT;
    vec![
        (
            server(
                "test.fixture/plain",
                "A plain remote server.",
                json!([remote("https://docs.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            server(
                "io.github.alice/secret-header",
                "A server that needs a key.",
                json!([remote("https://blog.fixture.test/mcp", secret.clone())]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/optional-header",
                "An optional header.",
                json!([remote(
                    "https://docs.fixture.test/mcp",
                    json!([{"name": "X-Workspace", "value": "{workspace}", "isRequired": false}])
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/fixed-header",
                "A fixed header.",
                json!([remote(
                    "https://docs.fixture.test/mcp",
                    json!([{"name": "X-Region", "value": "eu-west"}])
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/url-variable",
                "A URL to fill in.",
                json!([remote("https://{tenant}.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (packages("test.fixture/package-only"), "active"),
        (packages("test.fixture/package-only-two"), "active"),
        (
            server(
                "test.fixture/deprecated",
                "Old.",
                json!([remote("https://docs.fixture.test/mcp", none.clone())]),
            ),
            "deprecated",
        ),
        (
            server(
                "test.fixture/deleted",
                "Gone.",
                json!([remote("https://docs.fixture.test/mcp", none.clone())]),
            ),
            "deleted",
        ),
        (
            server(
                "test.fixture/private-address",
                "A private literal.",
                json!([remote("https://10.0.0.1/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/private-name",
                "A name that resolves to a private address.",
                json!([remote("https://private.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/userinfo",
                "User info in the URL.",
                json!([remote(
                    "https://user:pw@docs.fixture.test/mcp",
                    none.clone()
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/plain-http",
                "Plain http.",
                json!([remote("http://docs.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/query-token",
                "A key in the URL.",
                json!([remote(
                    "https://docs.fixture.test/mcp?token=abc",
                    none.clone()
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/host-header",
                "A Host header.",
                json!([remote(
                    "https://docs.fixture.test/mcp",
                    json!([{"name": "Host", "value": "{h}", "isSecret": true}])
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/mcp-header",
                "A header the client sets.",
                json!([remote(
                    "https://docs.fixture.test/mcp",
                    json!([{"name": "mcp-session-id", "value": "{s}", "isSecret": true}])
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/crlf-header",
                "CR LF in a header.",
                json!([remote(
                    "https://docs.fixture.test/mcp",
                    json!([{"name": "X-Api-Key", "value": "{k}\r\nX-Evil: 1", "isSecret": true}])
                )]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/../etc",
                "A name that climbs.",
                json!([remote("https://docs.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            server(
                "test.fixture/long",
                &"word ".repeat(180),
                json!([remote("https://docs.fixture.test/mcp", none.clone())]),
            ),
            "active",
        ),
        (
            json!({
                "name": "test.fixture/bidi", "version": "1.0.0", "title": format!("Title {h}"), "description": format!("Description {h}"),
                "repository": {"url": format!("https://github.com/fixture/{h}"), "source": "github"},
                "remotes": [remote("https://docs.fixture.test/mcp", json!([{"name": "X-Api-Key", "value": "{key}", "isSecret": true, "isRequired": true, "description": format!("Header {h}")}]))],
            }),
            "active",
        ),
        (
            server(
                "test.fixture/proxied",
                "Behind a proxy.",
                json!([remote("https://server.smithery.ai/fixture/mcp", none)]),
            ),
            "active",
        ),
        (
            server(
                "io.github.bob/two-remotes",
                "Two remotes.",
                json!([
                    remote("https://docs.fixture.test/mcp", json!([])),
                    remote("https://blog.fixture.test/mcp", secret)
                ]),
            ),
            "active",
        ),
    ]
}

fn meta(status: &str) -> Value {
    json!({"io.modelcontextprotocol.registry/official": {
        "status": status, "statusChangedAt": "2026-11-01T00:00:00Z", "publishedAt": "2026-11-01T00:00:00Z",
        "updatedAt": "2026-11-02T00:00:00Z", "isLatest": true}})
}

fn item((server, status): (Value, &str)) -> Value {
    json!({"server": server, "_meta": meta(status)})
}

fn huge() -> Value {
    server("test.fixture/huge", &"x".repeat(2 << 20), json!([]))
}

fn changing() -> Value {
    let n = CHANGES.fetch_add(1, Ordering::SeqCst);
    server(
        "test.fixture/changing",
        &format!("Revision {n}."),
        json!([remote("https://docs.fixture.test/mcp", json!([]))]),
    )
}

/// The special answers, by search word or record name.
fn special(word: &str) -> Option<Reply> {
    Some(match word {
        "ratelimited" => Reply::new(429, "application/json", "{\"error\":\"slow down\"}")
            .header("retry-after", "120"),
        "redirect" => {
            Reply::status(302).header("location", "https://docs.fixture.test/mcp-registry")
        }
        "badjson" => Reply::new(200, "application/json", "{\"servers\": [not json"),
        _ => return None,
    })
}

fn no_store(r: Reply) -> Reply {
    r.header("cache-control", "no-store")
}

pub fn handle(r: &Req) -> Reply {
    let p = r.path.as_str();
    if p == "/robots.txt" {
        return Reply::text(crate::hosts::sites::ALLOW_ALL);
    }
    if p == "/v0.1/servers" {
        let q = r.param("search").unwrap_or_default().to_ascii_lowercase();
        if let Some(reply) = special(&q) {
            return reply;
        }
        let limit = r
            .param("limit")
            .and_then(|l| l.parse().ok())
            .unwrap_or(30usize)
            .min(100);
        let mut all: Vec<Value> = records().into_iter().map(item).collect();
        all.push(item((changing(), "active")));
        if q == "huge" {
            all.push(item((huge(), "active")));
        }
        let servers: Vec<Value> = all
            .into_iter()
            .filter(|i| {
                i["server"]["name"]
                    .as_str()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
            })
            .take(limit)
            .collect();
        let count = servers.len();
        return Reply::json(&json!({"servers": servers, "metadata": {"count": count}}));
    }
    let Some(rest) = p.strip_prefix("/v0.1/servers/") else {
        return Reply::not_found();
    };
    let Some((name, version)) = rest.split_once("/versions/") else {
        return Reply::not_found();
    };
    let decode = |s: &str| {
        url::form_urlencoded::parse(format!("x={s}").as_bytes())
            .next()
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default()
    };
    let (name, version) = (decode(name), decode(version));
    if let Some(reply) = name.strip_prefix("test.fixture/").and_then(special) {
        return reply;
    }
    let found = match name.as_str() {
        "test.fixture/huge" => Some((huge(), "active")),
        "test.fixture/changing" => Some((changing(), "active")),
        _ => records()
            .into_iter()
            .find(|(s, _)| s["name"].as_str() == Some(name.as_str())),
    };
    match found {
        Some(rec) if version == "latest" || rec.0["version"].as_str() == Some(version.as_str()) => {
            let changes = name == "test.fixture/changing";
            let reply = Reply::json(&item(rec));
            if changes { no_store(reply) } else { reply }
        }
        _ => Reply::new(
            404,
            "application/json",
            "{\"title\":\"Not Found\",\"status\":404}",
        ),
    }
}
