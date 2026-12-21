//! `cargo run -p hae-fixture-web --example serve`: start the fixture web and print how to reach it.
//! It serves only on 127.0.0.1; stop it with Ctrl-C.

use hae_fixture_web::FixtureWeb;

#[tokio::main(flavor = "current_thread")]
async fn main() {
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
