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
        "::ffff:0:127.0.0.1",
        "::ffff:0:10.0.0.1",
        "::ffff:0:169.254.169.254",
        "2606:4700:1:2:0:5efe:c0a8:101",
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
        "::ffff:0:8.8.8.8",
        "2606:4700:1:2:0:5efe:808:808",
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

// ---- 0.3.1 GT0: the forge host rule (`HostPolicy`, `lan`, `check_host_url`, `host_client_with`) ----

use hae_net::ssrf::{HostPolicy, check_host_url, host_client_with, lan};

fn policy(lan: bool) -> HostPolicy {
    HostPolicy {
        lan,
        roots_pem: Vec::new(),
    }
}

/// D6 with [A5]: the classes a host opted in with `allow_private` may resolve to, and what it never may.
const LAN: &[&str] = &[
    "10.0.0.1",
    "10.255.255.255",
    "172.16.0.1",
    "172.31.255.255",
    "192.168.0.1",
    "192.168.255.255",
    "100.64.0.1",
    "100.100.100.199",
    "100.100.100.201",
    "100.127.255.255",
    "127.0.0.1",
    "127.255.255.254",
    "::1",
    "fc00::1",
    "fd12:3456::1",
    "fd00:ec2::253",
    "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
    "::ffff:10.0.0.1",
    "::ffff:192.168.1.1",
    "::ffff:127.0.0.1",
];
const NEVER: &[&str] = &[
    "0.0.0.0",
    "0.1.2.3",
    "169.254.0.1",
    "169.254.169.254",
    "100.100.100.200",
    "fd00:ec2::254",
    "fe80::1",
    "febf::1",
    "fec0::1",
    "224.0.0.1",
    "239.255.255.250",
    "ff02::1",
    "ff0e::1",
    "240.0.0.1",
    "255.255.255.255",
    "192.0.0.8",
    "192.0.2.1",
    "192.88.99.1",
    "198.18.0.1",
    "198.51.100.7",
    "203.0.113.9",
    "::",
    "::ffff:169.254.169.254",
    "::ffff:100.100.100.200",
    "::ffff:0.0.0.0",
    // every other embedded form is never `lan`, even of an allowed class
    "::127.0.0.1",
    "::10.0.0.1",
    "::ffff:0:10.0.0.1",
    "2606:4700:1:2:0:5efe:c0a8:101",
    "64:ff9b::a00:1",
    "64:ff9b::7f00:1",
    "64:ff9b::a9fe:a9fe",
    "64:ff9b:1::1",
    "2002:a00:1::",
    "2002:7f00:1::1",
    "2002:a9fe:a9fe::1",
    "100::1",
    "2001::1",
    "2001:0:4136:e378::1",
    "2001:db8::1",
];

#[test]
fn gt0_lan_is_d6_exactly_and_a_subset_of_private() {
    for ip in LAN {
        let ip: IpAddr = ip.parse().unwrap();
        assert!(lan(ip) && private(ip), "{ip} is an allowed class");
    }
    for ip in NEVER {
        let ip: IpAddr = ip.parse().unwrap();
        assert!(!lan(ip) && private(ip), "{ip} is never allowed");
    }
    for ip in ["8.8.8.8", "2606:4700::1111", "::ffff:8.8.8.8"] {
        assert!(!lan(ip.parse().unwrap()), "{ip} is public, not lan");
    }
    // `lan` implies `private` over one address of every range `private` knows, and a sweep of v4.
    for a in 0..=255u8 {
        for b in [0u8, 1, 16, 31, 64, 100, 127, 168, 254, 255] {
            let ip = IpAddr::from([a, b, 100, 200]);
            assert!(!lan(ip) || private(ip), "{ip}");
        }
    }
}

#[test]
fn gt0_check_host_url_lexical_half() {
    let ok = |s: &str, p: &HostPolicy| check_host_url(&u(s), p);
    // Opted in: reserved names, allowed literals and any port pass; the never classes do not.
    let on = policy(true);
    for s in [
        "https://git.home.arpa/api/v1",
        "https://localhost:3000/",
        "https://10.0.0.5:8443/",
        "https://[fd12::1]:3000/",
        "https://[::ffff:192.168.1.1]/",
    ] {
        assert_eq!(ok(s, &on), Ok(()), "{s}");
    }
    for s in [
        "https://169.254.169.254/",
        "https://100.100.100.200/",
        "https://[fd00:ec2::254]/",
        "https://[fe80::1]/",
        "https://[::ffff:169.254.169.254]/",
        "https://[64:ff9b::a9fe:a9fe]/",
        "https://224.0.0.1/",
    ] {
        assert!(matches!(ok(s, &on), Err(Refusal::Private(_))), "{s}");
    }
    assert!(matches!(
        ok("http://git.home.arpa/", &on),
        Err(Refusal::Scheme(_))
    ));
    assert!(matches!(
        ok("https://u:p@git.home.arpa/", &on),
        Err(Refusal::Userinfo)
    ));
    // Not opted in: everything `check_url` refuses, and https only.
    let off = policy(false);
    assert_eq!(ok("https://api.github.com/user", &off), Ok(()));
    assert!(matches!(
        ok("https://git.home.arpa/", &off),
        Err(Refusal::Reserved(_))
    ));
    assert!(matches!(
        ok("https://10.0.0.5/", &off),
        Err(Refusal::Private(_))
    ));
    assert!(matches!(
        ok("https://example.org:8443/", &off),
        Err(Refusal::Port(8443))
    ));
    assert!(matches!(
        ok("http://example.org/", &off),
        Err(Refusal::Scheme(_))
    ));
}

/// Every address of an answer is judged: one per class, with and without the opt-in. An allowed answer gets
/// past the check and fails only at the dial (nothing is mapped): `Unresolved`, never `Private`.
#[tokio::test]
async fn gt0_every_answered_address_is_checked_with_and_without_the_opt_in() {
    let no_dial = |_: IpAddr, _: u16| None;
    for (list, allowed_when_lan) in [(LAN, true), (NEVER, false)] {
        for ip in list {
            let answer: IpAddr = ip.parse().unwrap();
            let lookup = move |_: &str| vec![answer];
            for on in [true, false] {
                let got = host_client_with(
                    &u("https://forge.example.org/"),
                    "t",
                    &policy(on),
                    &lookup,
                    &no_dial,
                )
                .await;
                let refused =
                    matches!(got, Err(Refusal::Private(ref t)) if t.contains(&answer.to_string()));
                assert_eq!(refused, !(on && allowed_when_lan), "{ip} lan={on}");
            }
        }
    }
}

#[tokio::test]
async fn gt0_mixed_empty_and_rebinding_answers_through_the_host_client() {
    use hae_fixture_web::PUBLIC_STAND_IN;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let web = FixtureWeb::start().await;
    let d = web.resolver();
    let dial = move |ip: IpAddr, port: u16| d.dial(ip, port);
    let ten: IpAddr = "10.0.0.1".parse().unwrap();
    let meta: IpAddr = "169.254.169.254".parse().unwrap();
    // One refused address refuses the host (no mixed answers), before any connection; an empty answer too.
    for (answer, on) in [
        (vec![PUBLIC_STAND_IN, ten], false),
        (vec![ten], false),
        (vec![PUBLIC_STAND_IN, meta], true),
        (vec![ten, meta], true),
    ] {
        let a = answer.clone();
        let lookup = move |_: &str| a.clone();
        let got = host_client_with(
            &u("https://forge.example.org/"),
            "t",
            &policy(on),
            &lookup,
            &dial,
        )
        .await;
        assert!(
            matches!(got, Err(Refusal::Private(_))),
            "{answer:?} lan={on}"
        );
    }
    let none = |_: &str| Vec::new();
    let empty = host_client_with(
        &u("https://forge.example.org/"),
        "t",
        &policy(true),
        &none,
        &dial,
    )
    .await;
    assert!(matches!(empty, Err(Refusal::Unresolved(_))));
    // Rebinding: the first answer is public and the client is pinned to it; every request lands there and
    // nothing re-resolves. A rebuilt client (the 60 s rule) re-resolves into the metadata address: refused.
    let lookups = std::sync::Arc::new(AtomicUsize::new(0));
    let n = lookups.clone();
    let rebind = move |_: &str| match n.fetch_add(1, Ordering::SeqCst) {
        0 => vec![PUBLIC_STAND_IN],
        _ => vec![meta],
    };
    let trusted = HostPolicy {
        lan: true,
        roots_pem: FixtureWeb::root_pem().to_vec(),
    };
    let url = u("https://rebind.fixture.test/");
    let client = host_client_with(&url, "t", &trusted, &rebind, &dial)
        .await
        .unwrap();
    for _ in 0..3 {
        let body = client
            .get(url.clone())
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(body.contains("rebind.fixture.test was reached"));
    }
    assert_eq!(lookups.load(Ordering::SeqCst), 1, "pinned: one lookup");
    let again = host_client_with(&url, "t", &trusted, &rebind, &dial).await;
    assert!(matches!(again, Err(Refusal::Private(_))), "{again:?}");
    assert_eq!(web.requests_to("rebind.fixture.test").len(), 3);
    assert_eq!(web.requests().len(), 3, "{:?}", web.requests());
}

/// The roots of a policy are trusted by that client only: without them the fixture's certificate fails.
#[tokio::test]
async fn gt0_the_policy_roots_are_this_clients_only() {
    let web = FixtureWeb::start().await;
    let r = web.resolver();
    let lookup = move |h: &str| r.lookup(h).unwrap_or_default();
    let d = web.resolver();
    let dial = move |ip: IpAddr, port: u16| d.dial(ip, port);
    let url = u("https://docs.fixture.test/");
    let bare = host_client_with(&url, "t", &policy(true), &lookup, &dial)
        .await
        .unwrap();
    assert!(bare.get(url.clone()).send().await.is_err());
    let with = HostPolicy {
        lan: true,
        roots_pem: FixtureWeb::root_pem().to_vec(),
    };
    let trusted = host_client_with(&url, "t", &with, &lookup, &dial)
        .await
        .unwrap();
    assert!(trusted.get(url).send().await.unwrap().status().is_success());
}
