//! The stdio transport (WIRE §2, §3): `initialize` without a token, `paired: false`, the trust
//! screen capability dropped and `auto_respond` accepted; every refusal of the dispatcher.

mod common;

use std::sync::Arc;

use hae_serve::Server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Sends `lines` and returns one parsed answer per answered line.
async fn exchange(lines: &[String]) -> Vec<Value> {
    let server = Server::new(common::options(0), Arc::new(|_| {}));
    let (client, server_end) = tokio::io::duplex(16 * 1024 * 1024);
    let (server_read, server_write) = tokio::io::split(server_end);
    let task = tokio::spawn(hae_serve::stdio::serve_stdio(
        server,
        BufReader::new(server_read),
        server_write,
    ));
    let (client_read, mut client_write) = tokio::io::split(client);
    for line in lines {
        client_write.write_all(line.as_bytes()).await.unwrap();
        client_write.write_all(b"\n").await.unwrap();
    }
    client_write.shutdown().await.unwrap();
    drop(client_write);
    let mut out = Vec::new();
    let mut reader = BufReader::new(client_read).lines();
    while let Some(line) = reader.next_line().await.unwrap() {
        out.push(serde_json::from_str(&line).unwrap());
    }
    task.await.unwrap().unwrap();
    out
}

fn init(params: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params }).to_string()
}

#[tokio::test]
async fn stdio_initialize_needs_no_token_and_is_never_paired() {
    let replies = exchange(&[init(json!({
        "wire": 1, "client": { "name": "script", "version": "1" },
        "capabilities": { "trust_screen": true, "auto_respond": true }
    }))])
    .await;
    let result = &replies[0]["result"];
    assert_eq!(result["transport"], "stdio", "{replies:?}");
    assert_eq!(result["paired"], false);
}

#[tokio::test]
async fn stdio_refusals_of_the_dispatcher() {
    let replies = exchange(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"session/list","params":{}}"#.to_owned(),
        "{oops".to_owned(),
        "[1,2]".to_owned(),
        r#"{"jsonrpc":"2.0","method":"initialize","params":{}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":{"x":1},"method":"initialize"}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"wire":2,"client":{"name":"t","version":"1"}}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{"nonsense":true}}"#.to_owned(),
        init(json!({ "wire": 1, "client": { "name": "t", "version": "1" } })),
        r#"{"jsonrpc":"2.0","id":5,"method":"no/such","params":{}}"#.to_owned(),
        init(json!({ "wire": 1, "client": { "name": "t", "version": "1" } })),
    ])
    .await;
    let codes: Vec<i64> = replies
        .iter()
        .map(|r| r["error"]["code"].as_i64().unwrap_or(0))
        .collect();
    assert_eq!(
        codes,
        [
            -32001, -32700, -32600, -32600, -32600, -32002, -32602, 0, -32601, -32600
        ],
        "{replies:#?}"
    );
    assert_eq!(replies[5]["error"]["data"]["server_wire"], 1);
    assert!(replies[1]["id"].is_null() && replies[2]["id"].is_null());
    assert_eq!(replies[0]["id"], 1);
}

#[tokio::test]
async fn stdio_line_over_4_mib_is_32600_and_the_next_line_still_works() {
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"x","params":"{}"}}"#,
        "a".repeat(4 * 1024 * 1024)
    );
    let replies = exchange(&[
        big,
        init(json!({ "wire": 1, "client": { "name": "t", "version": "1" } })),
    ])
    .await;
    assert_eq!(replies[0]["error"]["code"], -32600, "{:?}", replies[0]);
    assert!(replies[1]["result"].is_object(), "{:?}", replies[1]);
}

#[tokio::test]
async fn stdio_invalid_utf8_is_a_parse_error() {
    let server = Server::new(common::options(0), Arc::new(|_| {}));
    let input: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"\xff\"}\n";
    let (writer, mut reader) = tokio::io::duplex(64 * 1024);
    hae_serve::stdio::serve_stdio(server, BufReader::new(input), writer)
        .await
        .unwrap();
    let mut out = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut out)
        .await
        .unwrap();
    let reply: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(reply["error"]["code"], -32700);
}
