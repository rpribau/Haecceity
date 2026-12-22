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
///
/// 0.3.1 GT0 closes it: the gate is now the forge host rule (`host::client`, resolve and pin for every
/// forge host). The one call site changed, as the bug file says it must: `passes` asks the new gate
/// with this test's own resolver as the lookup (`host::client_with`, [A7]); the resolver, the host
/// name and the assertion stay, and the old lexical call is kept as a second assertion.
#[tokio::test]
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
    // The lexical half still passes the name (it has no resolver, by design).
    assert!(hae_forge::github::check_url(&api).is_ok());
    let ghe = hae_config::ForgeConfig {
        kind: Some("github".into()),
        allow_private: true, // no effect for kind github
        ..Default::default()
    };
    let rule = hae_forge::host::rule(host, Some(&ghe)).unwrap();
    assert!(!rule.policy.lan);
    let url = hae_forge::host::check_url(&api, &rule).unwrap();
    // Were the gate to pass, the request would land on the fake forge.
    let dial = move |_: IpAddr, _: u16| Some(fake);
    let gate = hae_forge::host::client_with(&url, &rule, &resolve, &dial).await;
    if let Ok(client) = &gate {
        let _ = client.get(url.clone()).send().await;
    }
    let passes = gate.is_ok();
    let private = resolve(host).into_iter().any(hae_net::ssrf::private);
    assert!(
        !(passes && private),
        "the forge gate passes {api}, which resolves to {} (loopback): the token would go there",
        fake.ip()
    );
    assert!(forge.seen().is_empty(), "no request reached the address");
    let refusal = gate.err().map(|e| e.to_string()).unwrap_or_default();
    assert_eq!(
        refusal,
        "ghe.acme-corp.com resolves to 127.0.0.1, a private address; GitHub Enterprise on a \
         private network is not supported."
    );
}
