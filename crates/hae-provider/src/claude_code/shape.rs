//! The `HAE_CLAUDE_SHAPE` diagnostic (CS2): the SHAPE of what one `claude-subscription` turn
//! sent and what came back, with nothing secret in it. Text, tokens and identifiers become their
//! lengths; what is kept verbatim is Claude Code's own constant wording (its identity line, the
//! billing header's version and caller name) and non-secret protocol values (types, roles, model,
//! beta names, the User-Agent, the plan-window headers), because those are what decide how
//! Anthropic classifies a request. Never an authorization value, a body text or a route.

use axum::http::{HeaderMap, Method};
use serde_json::{Map, Value, json};
use std::io::Write;

/// The switch: a file path; each turn appends one JSON line there.
pub const SHAPE_ENV: &str = "HAE_CLAUDE_SHAPE";

/// Append one line to the shape file (best effort: a diagnostic never fails a turn).
pub fn append(path: &str, line: &Value) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Request headers whose values are protocol, not secrets.
const REQUEST_VALUES: &[&str] = &[
    "user-agent",
    "anthropic-version",
    "anthropic-beta",
    "content-type",
    "accept",
    "accept-encoding",
    "content-encoding",
    "x-app",
    "anthropic-dangerous-direct-browser-access",
];
/// Answer headers whose values say how the request was classified and metered.
const RESPONSE_PREFIXES: &[&str] = &[
    "anthropic-ratelimit-unified-",
    "x-should-retry",
    "retry-after",
];
/// Claude Code's own identity lines (Claude Code 2.1.332), kept verbatim when a system block is one.
const IDENTITY: &[&str] = &[
    "You are Claude Code, Anthropic's official CLI for Claude.",
    "You are Claude Code, Anthropic's official CLI for Claude, running within the Claude Agent SDK.",
    "You are a Claude agent, built on Anthropic's Claude Agent SDK.",
];
/// Billing-header fields whose values are Claude Code's version, caller name or flags.
const BILLING_VALUES: &[&str] = &[
    "cc_version",
    "cc_entrypoint",
    "cch",
    "cc_workload",
    "cc_is_subagent",
    "cc_gateway",
];
/// Keys whose string values are protocol words.
const WORD_KEYS: &[&str] = &[
    "type",
    "role",
    "model",
    "ttl",
    "display",
    "effort",
    "stop_reason",
];

fn len(s: &str) -> Value {
    Value::String(format!("<len {}>", s.chars().count()))
}

/// `x-anthropic-billing-header: cc_version=…; cc_entrypoint=…; …` with ids replaced by lengths.
fn billing(text: &str) -> Option<Value> {
    let rest = text.strip_prefix("x-anthropic-billing-header:")?;
    let fields: Vec<String> = rest
        .split(';')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(|f| match f.split_once('=') {
            Some((k, v)) if BILLING_VALUES.contains(&k) => format!("{k}={v}"),
            Some((k, v)) => format!("{k}=<len {}>", v.chars().count()),
            None => format!("<len {}>", f.chars().count()),
        })
        .collect();
    Some(Value::String(format!(
        "x-anthropic-billing-header: {}",
        fields.join("; ")
    )))
}

fn text_value(key: &str, s: &str) -> Value {
    if WORD_KEYS.contains(&key) {
        return Value::String(s.to_owned());
    }
    if key == "text" {
        if IDENTITY.contains(&s) {
            return Value::String(s.to_owned());
        }
        if let Some(b) = billing(s) {
            return b;
        }
    }
    if key == "name"
        && let Some(rest) = s.strip_prefix("mcp__")
        && let Some((server, tool)) = rest.split_once("__")
    {
        // The server segment is the harness's name on the wire; the tool name is an identifier.
        return Value::String(format!("mcp__{server}__<len {}>", tool.chars().count()));
    }
    len(s)
}

/// The structure of a JSON value: keys and numbers kept, strings replaced (see [`text_value`]).
pub fn body(value: &Value) -> Value {
    fn walk(key: &str, v: &Value) -> Value {
        match v {
            Value::String(s) => text_value(key, s),
            Value::Array(items) => Value::Array(items.iter().map(|i| walk(key, i)).collect()),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), walk(k, v)))
                    .collect::<Map<String, Value>>(),
            ),
            other => other.clone(),
        }
    }
    walk("", value)
}

fn headers(map: &HeaderMap, keep: impl Fn(&str) -> bool) -> Value {
    let mut out = Map::new();
    for (name, value) in map {
        let shown = match value.to_str() {
            Ok(v) if keep(name.as_str()) => Value::String(v.to_owned()),
            Ok(v) => len(v),
            Err(_) => Value::String(format!("<{} bytes>", value.len())),
        };
        out.insert(name.as_str().to_owned(), shown);
    }
    Value::Object(out)
}

/// What the relay forwarded: method, path (without the random route), headers, body shape.
pub fn request(method: &Method, path: &str, sent: &HeaderMap, payload: &[u8], gzip: bool) -> Value {
    let parsed = serde_json::from_slice::<Value>(payload)
        .map(|v| body(&v))
        .unwrap_or_else(|_| json!(format!("<{} bytes, not JSON>", payload.len())));
    json!({
        "method": method.as_str(),
        "path": path,
        "gzip": gzip,
        "headers": headers(sent, |n| REQUEST_VALUES.contains(&n)),
        "body": parsed,
    })
}

/// The answer's head: status and headers.
pub fn response(status: u16, received: &HeaderMap) -> Value {
    json!({
        "status": status,
        "headers": headers(received, |n| n == "content-type"
            || RESPONSE_PREFIXES.iter().any(|p| n.starts_with(p))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_tokens_and_ids_become_lengths_and_protocol_stays() {
        let v = json!({
            "model": "claude-sonnet-5-5",
            "metadata": {"user_id": "user_abc_account_123_session_456"},
            "system": [
                {"type": "text", "text": "x-anthropic-billing-header: cc_version=2.1.332.a1b; cc_entrypoint=hae; cc_prev_req=req_0123;"},
                {"type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude.", "cache_control": {"type": "ephemeral", "ttl": "1h"}},
                {"type": "text", "text": "You are Haecceity."},
            ],
            "messages": [{"role": "user", "content": [{"type": "text", "text": "di hola"}]}],
            "tools": [{"name": "mcp__hae__read", "input_schema": {"type": "object"}}],
            "max_tokens": 32000,
        });
        let s = body(&v);
        assert_eq!(s["model"], "claude-sonnet-5-5");
        assert_eq!(s["metadata"]["user_id"], "<len 32>");
        assert_eq!(
            s["system"][0]["text"],
            "x-anthropic-billing-header: cc_version=2.1.332.a1b; cc_entrypoint=hae; cc_prev_req=<len 8>"
        );
        assert_eq!(s["system"][1]["text"], IDENTITY[0]);
        assert_eq!(s["system"][1]["cache_control"]["ttl"], "1h");
        assert_eq!(s["system"][2]["text"], "<len 18>");
        assert_eq!(s["messages"][0]["content"][0]["text"], "<len 7>");
        assert_eq!(s["tools"][0]["name"], "mcp__hae__<len 4>");
        assert_eq!(s["max_tokens"], 32000);

        let mut h = HeaderMap::new();
        h.insert(
            "authorization",
            "Bearer sk-ant-oat01-SECRET".parse().unwrap(),
        );
        h.insert(
            "user-agent",
            "claude-cli/2.1.332 (external, hae)".parse().unwrap(),
        );
        let r = request(&Method::POST, "/v1/messages?beta=true", &h, b"{}", false);
        assert_eq!(r["headers"]["authorization"], "<len 26>");
        assert_eq!(
            r["headers"]["user-agent"],
            "claude-cli/2.1.332 (external, hae)"
        );
        assert!(!r.to_string().contains("SECRET"));
    }
}
