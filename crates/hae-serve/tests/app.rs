//! The desktop app's transport (DESKTOP-APP.md S2): `initialize` answers as to a paired page, with
//! no token, and may show the trust screen; the same words over stdio never do.

mod common;

use hae_protocol::wire::Transport;
use hae_serve::Server;
use hae_serve::rpc::{Connection, Outcome};
use serde_json::{Value, json};

fn initialize(transport: Transport, capabilities: &Value) -> (Connection, Value) {
    let server = Server::new(common::options(0), std::sync::Arc::new(|_| {}));
    let (connection, _out) = Connection::new(server, transport);
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": capabilities,
    }});
    let Some(Outcome::Reply(reply)) = connection.handle(&line.to_string()) else {
        panic!("not answered inline")
    };
    (connection, serde_json::from_str(&reply).unwrap())
}

#[test]
fn the_app_transport_may_decide_trust_and_stdio_may_not() {
    let person = json!({"interactive": true, "trust_screen": true});
    let (app, reply) = initialize(Transport::App, &person);
    assert_eq!(reply["result"]["transport"], "app", "{reply}");
    assert_eq!(reply["result"]["paired"], true);
    // The gates of the host ask for exactly these three.
    let caps = app.capabilities();
    assert!(app.paired() && caps.interactive && caps.trust_screen);

    let (stdio, reply) = initialize(Transport::Stdio, &person);
    assert_eq!(reply["result"]["transport"], "stdio", "{reply}");
    assert_eq!(reply["result"]["paired"], false);
    assert!(!stdio.paired() && !stdio.capabilities().trust_screen);

    // A person's front end answers its own asks.
    let (app, reply) = initialize(Transport::App, &json!({"auto_respond": true}));
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert!(!app.initialized());
}

/// Settings › About: the page compares its own build with this one.
#[test]
fn a_page_learns_the_build_that_version_prints_and_stdio_does_not() {
    let person = json!({"interactive": true, "trust_screen": true});
    let build: Value = serde_json::from_str(include_str!("../web/BUILD.json")).unwrap();
    let id = &build["sources_sha256"].as_str().unwrap()[..12];
    let (_app, reply) = initialize(Transport::App, &person);
    assert_eq!(reply["result"]["web_ui"], id, "{reply}");
    let (_stdio, reply) = initialize(Transport::Stdio, &person);
    assert!(reply["result"].get("web_ui").is_none(), "{reply}");
}
