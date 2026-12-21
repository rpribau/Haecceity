//! T48 retest: the forge adapter's address rule (docs/bugs/T48-017.md). No DNS is queried: the
//! resolver is the test's own override, and the only server is the loopback fake forge.

use hae_fixture_forge::FakeForge;
use std::net::{IpAddr, SocketAddr};

/// T48-017: `check_url` (the adapter's only address gate, T13) refuses a private or loopback
/// *literal* but never resolves a name, and the adapter's client (`auth::http`) has no resolver
/// hook: a public-looking GitHub Enterprise name (`forge.<host>`, `kind: github`) whose DNS
/// answers a loopback or private address is sent the token. The override below answers what such
/// a name could resolve to (here the fake forge's own loopback socket); the web engine refuses
/// the same answer at resolve time (`hae_net::ssrf::resolve_checked`).
#[tokio::test]
#[ignore = "T48-017"]
async fn t48_017_a_public_name_that_resolves_to_loopback_passes_the_forge_gate() {
    let forge = FakeForge::start().await;
    let fake: SocketAddr = forge
        .url()
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .parse()
        .unwrap();
    let resolve = |name: &str| -> Vec<IpAddr> {
        assert_eq!(name, "ghe.acme-corp.com");
        vec![fake.ip()]
    };
    let host = "ghe.acme-corp.com";
    let api = hae_forge::github::api_base(host);
    assert_eq!(api, "https://ghe.acme-corp.com/api/v3");
    let passes = hae_forge::github::check_url(&api).is_ok();
    let private = resolve(host).into_iter().any(hae_net::ssrf::private);
    assert!(
        !(passes && private),
        "the forge gate passes {api}, which resolves to {} (loopback): the token would go there",
        fake.ip()
    );
}
