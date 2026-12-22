//! `cargo run -p hae-fixture-web --example serve`: start the fixture web and print how to reach it.
//! `… --example serve -- --registry`: the MCP registry mock alone, on plain loopback (MC1).
//! It serves only on 127.0.0.1; stop it with Ctrl-C.

use hae_fixture_web::FixtureWeb;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if std::env::args().any(|a| a == "--registry") {
        let web = FixtureWeb::start_registry().await;
        println!("MCP registry mock on http://{} (plain http)", web.addr());
        println!(
            "use: \"mcp_catalog\": {{ \"url\": \"http://{}\" }}",
            web.addr()
        );
        return std::future::pending::<()>().await;
    }
    let web = FixtureWeb::start().await;
    let addr = web.addr();
    println!("fixture web on {addr} (TLS and plain http on the same port)");
    println!("trust: crates/hae-tools/tests/fixtures/tls-root.pem");
    println!(
        "example: curl --cacert crates/hae-tools/tests/fixtures/tls-root.pem --resolve docs.fixture.test:{port}:127.0.0.1 https://docs.fixture.test:{port}/",
        port = addr.port()
    );
    println!("hosts:");
    for h in FixtureWeb::hosts() {
        println!("  {h}");
    }
    std::future::pending::<()>().await;
}
