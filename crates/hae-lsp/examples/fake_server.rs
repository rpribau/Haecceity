//! Minimal language server over stdio, used by the integration tests.
//!
//! On `initialize` it first asks `workspace/configuration` for two items and exits with 3
//! unless the answer is `[null, null]`. On `didSave` it publishes one diagnostic per line of
//! the document containing `ERROR` (severity 1), `WARN` (2) or `NOSEV` (no severity).
//! `FAKE_LSP_MODE` changes that: `twice` (first publish has only the first error, the full set
//! follows 50 ms later), `stale` (a wrong-version publish first), `silent` (never publishes),
//! `crash` (exits on `didOpen`), `badinit` (`initialize` fails), `hang` (ignores `shutdown`
//! and `exit`). `FAKE_LSP_PID=<file>` writes the process id there; `FAKE_LSP_REPORT_ENV=<name>`
//! adds the error `<name> is set` when that variable is in the environment.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn read(r: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("Content-Length: ") {
            length = n.parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn write(msg: &Value) {
    let body = msg.to_string();
    let mut out = std::io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    out.flush().unwrap();
}

fn diagnostics(text: &str, only_first: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for (line, content) in text.lines().enumerate() {
        for (word, severity) in [("ERROR", Some(1)), ("WARN", Some(2)), ("NOSEV", None)] {
            if let Some(character) = content.find(word) {
                let mut d = json!({
                    "range": {
                        "start": {"line": line, "character": character},
                        "end": {"line": line, "character": content.len()},
                    },
                    "message": content.trim(),
                });
                if let Some(severity) = severity {
                    d["severity"] = json!(severity);
                }
                out.push(d);
            }
        }
    }
    if let Ok(name) = std::env::var("FAKE_LSP_REPORT_ENV")
        && std::env::var_os(&name).is_some()
    {
        out.push(json!({
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
            "severity": 1,
            "message": format!("{name} is set"),
        }));
    }
    if only_first {
        out.truncate(1);
    }
    out
}

fn publish(uri: &Value, version: Option<i64>, diagnostics: Vec<Value>) {
    let mut params = json!({"uri": uri, "diagnostics": diagnostics});
    if let Some(v) = version {
        params["version"] = json!(v);
    }
    write(
        &json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params}),
    );
}

fn main() {
    let mode = std::env::var("FAKE_LSP_MODE").unwrap_or_default();
    if let Ok(file) = std::env::var("FAKE_LSP_PID") {
        std::fs::write(file, std::process::id().to_string()).unwrap();
    }
    let stdin = std::io::stdin();
    let mut r = stdin.lock();
    let mut text = String::new();
    let mut version = 0;
    while let Some(msg) = read(&mut r) {
        let id = msg.get("id").cloned();
        let doc = &msg["params"]["textDocument"];
        match msg["method"].as_str().unwrap_or_default() {
            "initialize" => {
                write(
                    &json!({"jsonrpc": "2.0", "id": "cfg", "method": "workspace/configuration",
                    "params": {"items": [{"section": "a"}, {"section": "b"}]}}),
                );
                let answer = read(&mut r).unwrap_or_default();
                if answer["id"] != "cfg" || answer["result"] != json!([null, null]) {
                    std::process::exit(3);
                }
                if mode == "badinit" {
                    write(
                        &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": "boom"}}),
                    );
                } else {
                    write(
                        &json!({"jsonrpc": "2.0", "id": id, "result": {"capabilities": {"textDocumentSync": 1}}}),
                    );
                }
            }
            "textDocument/didOpen" => {
                if mode == "crash" {
                    std::process::exit(1);
                }
                text = doc["text"].as_str().unwrap_or_default().into();
                version = doc["version"].as_i64().unwrap_or_default();
            }
            "textDocument/didChange" => {
                text = msg["params"]["contentChanges"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                version = doc["version"].as_i64().unwrap_or_default();
            }
            "textDocument/didSave" => match mode.as_str() {
                "silent" => {}
                "twice" => {
                    publish(&doc["uri"], Some(version), diagnostics(&text, true));
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    publish(&doc["uri"], Some(version), diagnostics(&text, false));
                }
                "stale" => {
                    let stale = vec![
                        json!({"range": {"start": {"line": 0, "character": 0}}, "severity": 1, "message": "STALE"}),
                    ];
                    publish(&doc["uri"], Some(version - 1), stale);
                    publish(&doc["uri"], Some(version), diagnostics(&text, false));
                }
                _ => publish(&doc["uri"], None, diagnostics(&text, false)),
            },
            "shutdown" if mode != "hang" => {
                write(&json!({"jsonrpc": "2.0", "id": id, "result": null}))
            }
            "exit" if mode != "hang" => std::process::exit(0),
            _ => {}
        }
    }
    if mode == "hang" {
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
}
