//! S10 (addresses, spellings, names, pinning, rebinding) and S16 (allow and deny lists).
mod common;

use std::net::IpAddr;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::ssrf::{check_url, pinned_client, private};
use hae_net::{DomainList, Lists, Net, NetError, RedirectPolicy, Refusal, Request, Role, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn s10_address_table() {
    // One row per IANA special-purpose range of §3.1 [A13], plus the embedded-IPv4 forms.
    let refused = [
        "0.0.0.0",
        "0.255.255.255",
        "10.0.0.1",
        "10.255.255.255",
        "100.64.0.1",
        "100.127.255.255",
        "127.0.0.1",
        "127.1.2.3",
        "169.254.169.254",
        "172.16.0.1",
        "172.31.255.255",
        "192.0.0.8",
        "192.0.2.1",
        "192.88.99.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.19.255.255",
        "198.51.100.7",
        "203.0.113.9",
        "224.0.0.1",
        "239.255.255.250",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:0:0",
        "::127.0.0.1",
        "::10.0.0.1",
        "64:ff9b::7f00:1",
        "64:ff9b::a00:1",
        "64:ff9b:1::1",
        "100::1",
        "2001::1",
        "2001:0:4136:e378::1",
        "2001:10::1",
        "2001:20::1",
        "2001:db8::1",
        "2002:7f00:1::1",
        "2002:a00:1::",
        "2002:c0a8:101::1",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "febf::1",
        "fec0::1",
        "ff02::1",
        "ff0e::1",
    ];
    let public = [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.215.14",
        "100.63.255.255",
        "100.128.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "192.0.1.1",
        "192.88.98.1",
        "192.169.0.1",
        "198.17.255.255",
        "198.20.0.0",
        "198.51.101.1",
        "203.0.114.1",
        "223.255.255.255",
        "140.82.112.3",
        "2606:4700::1111",
        "2a00:1450:4001::1",
        "::ffff:8.8.8.8",
        "64:ff9b::808:808",
        "2002:808:808::1",
        "2001:4860:4860::8888",
        "2606:50c0:8000::154",
    ];
    for ip in refused {
        assert!(
            private(ip.parse::<IpAddr>().unwrap()),
            "{ip} must be refused"
        );
    }
    for ip in public {
        assert!(!private(ip.parse::<IpAddr>().unwrap()), "{ip} is public");
    }
    assert!(refused.len() + public.len() >= 60);
}

#[test]
fn s10_url_spellings_schemes_ports_and_names() {
    let lists = Lists::default();
    let refused = [
        // IPv4 literal spellings (`url` normalises them; each lands on a private address)
        ("http://2130706433/", "private"),
        ("http://0177.0.0.1/", "private"),
        ("http://0x7f.1/", "private"),
        ("http://127.1/", "private"),
        ("http://0x7f000001/", "private"),
        ("http://017700000001/", "private"),
        ("http://10.1/", "private"),
        ("http://[::1]/", "private"),
        ("http://[::ffff:127.0.0.1]/", "private"),
        ("http://[::ffff:7f00:1]/", "private"),
        ("http://[64:ff9b::a9fe:a9fe]/", "private"),
        ("http://169.254.169.254/latest/meta-data/", "private"),
        // names
        ("http://localhost/", "reserved"),
        ("http://LOCALHOST./", "reserved"),
        ("http://a.localhost/", "reserved"),
        ("http://intranet/", "reserved"),
        ("http://printer.local/", "reserved"),
        ("http://db.internal/", "reserved"),
        ("http://nas.home.arpa/", "reserved"),
        ("http://x.test/", "reserved"),
        ("http://a.fixture.test/", "reserved"),
        ("http://x.invalid/", "reserved"),
        ("http://www.example/", "reserved"),
        ("http://abc.onion/", "reserved"),
        // schemes, userinfo, ports
        ("file:///etc/passwd", "scheme"),
        ("ftp://ftp.example.com/", "scheme"),
        ("data:text/plain,hi", "scheme"),
        ("javascript:alert(1)", "scheme"),
        ("gopher://example.com/", "scheme"),
        ("https://user:pass@example.com/", "userinfo"),
        ("https://user@example.com/", "userinfo"),
        ("https://example.com:22/", "port"),
        ("http://example.com:8080/", "port"),
    ];
    for (url, why) in refused {
        let e = check_url(&u(url), &lists).unwrap_err();
        let ok = match why {
            "private" => matches!(e, Refusal::Private(_)),
            "reserved" => matches!(e, Refusal::Reserved(_)),
            "scheme" => matches!(e, Refusal::Scheme(_)),
            "userinfo" => matches!(e, Refusal::Userinfo),
            "port" => matches!(e, Refusal::Port(_)),
            _ => false,
        };
        assert!(ok, "{url}: {e:?}");
    }
    for url in [
        "https://example.com/",
        "http://example.com:80/",
        "https://docs.rs:443/x",
        "https://93.184.215.14/",
        "https://xn--bcher-kva.example.com/",
    ] {
        assert_eq!(check_url(&u(url), &lists), Ok(()), "{url}");
    }
    // Zone ids never parse into a URL, so they never reach a request.
    for url in ["http://[fe80::1%eth0]/", "http://[fe80::1%25eth0]/"] {
        assert!(Url::parse(url).is_err(), "{url}");
    }
    // A port is allowed only through a host:port allow entry.
    let allow = Lists {
        allow: DomainList(vec!["dev.example.com:8443".into()]),
        deny: DomainList::default(),
    };
    assert_eq!(
        check_url(&u("https://dev.example.com:8443/"), &allow),
        Ok(())
    );
    assert!(matches!(
        check_url(&u("https://dev.example.com:8444/"), &allow),
        Err(Refusal::Port(8444))
    ));
}

#[tokio::test]
async fn s10_pinned_client_refuses_private_literals() {
    for url in [
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://10.0.0.1/",
        "https://[::ffff:192.168.0.1]/",
    ] {
        assert!(
            matches!(pinned_client(&u(url), "t").await, Err(Refusal::Private(_))),
            "{url}"
        );
    }
}

#[tokio::test]
async fn s10_private_mixed_and_empty_answers_refuse_the_whole_host() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for host in ["private", "mixed", "v6mapped"] {
        let e = net
            .get(Request::get(
                u(&format!("https://{host}.fixture.test/")),
                Role::Fetch,
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(e, NetError::Refused(Refusal::Private(_))),
            "{host}: {e:?}"
        );
    }
    for host in ["empty.fixture.test", "nowhere.fixture.test"] {
        let e = net
            .get(Request::get(u(&format!("https://{host}/")), Role::Fetch))
            .await
            .unwrap_err();
        assert!(
            matches!(e, NetError::Refused(Refusal::Unresolved(_))),
            "{host}: {e:?}"
        );
    }
    assert!(web.requests().is_empty(), "{:?}", web.requests());
}

#[tokio::test]
async fn s10_dns_rebinding_double_answer_is_pinned() {
    // rebind.fixture.test answers the public stand-in once, then 127.0.0.1 on every later lookup. The fetcher
    // resolves once per host and minute and connects only to the checked answer: every request lands, none
    // re-resolves into loopback.
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for path in ["/", "/a", "/b"] {
        let r = net
            .get(Request::get(
                u(&format!("https://rebind.fixture.test{path}")),
                Role::Fetch,
            ))
            .await
            .unwrap();
        assert!(String::from_utf8_lossy(&r.body).contains("rebind.fixture.test was reached"));
    }
    // http first tries https, then the same pinned answer: still one lookup.
    net.get(Request::get(u("http://rebind.fixture.test/c"), Role::Fetch))
        .await
        .unwrap();
    assert_eq!(web.requests_to("rebind.fixture.test").len(), 4);
}

#[tokio::test]
async fn s16_allow_and_deny_lists_restrict_every_request() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let with = |allow: &[&str], deny: &[&str]| {
        let mut cfg = config(dir.path());
        cfg.allow = DomainList(allow.iter().map(|s| s.to_string()).collect());
        cfg.deny = DomainList(deny.iter().map(|s| s.to_string()).collect());
        Net::for_tests_with(cfg, web.resolver(), false)
    };
    let n = with(&[], &["docs.fixture.test"]);
    let e = n
        .get(Request::get(u("https://docs.fixture.test/"), Role::Fetch))
        .await
        .unwrap_err();
    assert!(matches!(e, NetError::Refused(Refusal::Denied(_))), "{e:?}");
    let mut req = Request::get(u("https://traps.fixture.test/redirect/cross"), Role::Fetch);
    req.redirects = RedirectPolicy::FollowChecked;
    let e = n.get(req.clone()).await.unwrap_err();
    assert!(
        matches!(e, NetError::Refused(Refusal::Denied(_))),
        "redirect hop checked too: {e:?}"
    );
    assert!(web.requests_to("docs.fixture.test").is_empty());
    assert_eq!(web.requests_to("traps.fixture.test").len(), 1);

    let n = with(&["*.fixture.test"], &["docs.fixture.test"]);
    n.get(Request::get(u("https://blog.fixture.test/"), Role::Fetch))
        .await
        .unwrap();
    assert!(matches!(
        n.get(req).await,
        Err(NetError::Refused(Refusal::Denied(_)))
    ));
    let n = with(&["traps.fixture.test"], &[]);
    let e = n
        .get(Request::get(u("https://blog.fixture.test/"), Role::Crawl))
        .await
        .unwrap_err();
    assert!(
        matches!(e, NetError::Refused(Refusal::NotAllowed(_))),
        "{e:?}"
    );
    assert!(web.requests_to("docs.fixture.test").is_empty());
}
