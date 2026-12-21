//! T45 (WE13): repros of the fetcher-level findings, fixed in WE14a and kept as permanent tests.

use hae_net::{Robots, Role, Url};

/// T45-015: RFC 9309 §2.2.2 compares paths after decoding percent-encoded octets other than reserved
/// characters, on both sides (its own example: `/foo/bar/%62%61%7A` matches `/foo/bar/baz`). The gate decodes
/// the request path's unreserved ASCII only and leaves the rule as written, so an encoded rule misses the plain
/// path, and a lower-case escape of a non-ASCII rule misses the rule's upper-case encoding.
#[test]
fn t45_015_robots_percent_encoding_is_compared_one_sided() {
    let cases = [
        // (robots.txt, URL as the model or a page writes it)
        (
            "User-agent: *\nDisallow: /%7Ejoe/\n",
            "https://h.example/~joe/private",
        ),
        (
            "User-agent: *\nDisallow: /foo/bar/%62%61%7A\n",
            "https://h.example/foo/bar/baz",
        ),
        (
            "User-agent: *\nDisallow: /café/\n",
            "https://h.example/caf%c3%a9/menu",
        ),
        (
            "User-agent: *\nDisallow: /%C3%BCber/\n",
            "https://h.example/%c3%bcber/x",
        ),
    ];
    let mut allowed = Vec::new();
    for (txt, url) in cases {
        let r = Robots::parse(txt.as_bytes(), Role::Fetch);
        // What the gate passes (`lib.rs` `robots_gate`): the URL's path and query as `url` keeps them.
        let u = Url::parse(url).unwrap();
        let mut path = u.path().to_owned();
        if let Some(q) = u.query() {
            path.push('?');
            path.push_str(q);
        }
        if r.allows(&path) {
            allowed.push(format!("{url} under {txt:?}"));
        }
    }
    assert!(
        allowed.is_empty(),
        "allowed although disallowed: {allowed:#?}"
    );
}

/// Held (S10): spellings beyond WE1's table, each refused before any DNS or connection. The URL parser
/// normalises IPv4 forms and IDN before `check_url`, so every one reaches the private-range or reserved-name rule.
#[test]
fn s10_more_spellings_are_refused_before_dns() {
    let lists = hae_net::Lists::default();
    for raw in [
        "http://[::ffff:7f00:1]/",
        "http://[::127.0.0.1]/",
        "http://[0:0:0:0:0:ffff:a9fe:a9fe]/latest/meta-data/",
        "http://[64:ff9b::a9fe:a9fe]/",
        "http://[2002:7f00:1::]/",
        "http://[2001:0:4136:e378:8000:63bf:3fff:fdd2]/",
        "http://[fd00:ec2::254]/",
        "http://[fe80::1]/",
        "http://0x7f.1/",
        "http://0177.0.0.1/",
        "http://017700000001/",
        "http://2852039166/",
        "http://127.1/",
        "http://0/",
        "http://0.0.0.0/",
        "http://100.100.100.200/",
        "https://localhost./",
        "https://LOCALHOST/",
        "https://foo.localhost/",
        "https://ⓛocalhost/",
        "https://metadata.google.internal/",
        "https://router.lan/",
        "https://printer.local/",
        "https://nas.home.arpa/",
        "https://intranet/",
        "https://user@docs.rs/",
        "https://:pw@docs.rs/",
        "https://docs.rs:8443/",
        "ftp://docs.rs/",
        "file:///etc/passwd",
        "gopher://docs.rs/",
    ] {
        let url = Url::parse(raw).unwrap();
        assert!(
            hae_net::ssrf::check_url(&url, &lists).is_err(),
            "{raw} passed check_url"
        );
    }
}

/// Held (S4, S22, R§13.2 bombs and endless bodies): every trap of the fixture ends in a value, within the caps and
/// the deadline, never a panic; a 418 marks the host blocked for the role.
#[tokio::test]
async fn s22_traps_end_at_the_caps_and_deadlines() {
    use hae_net::{NetError, Request};
    let fixture = hae_fixture_web::FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = hae_net::Net::for_tests(
        hae_net::NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 0,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    type Check = fn(&NetError) -> bool;
    let cases: [(&str, Check); 8] = [
        ("/bomb.gz", |e: &NetError| matches!(e, NetError::TooLarge)),
        ("/double-gzip", |e: &NetError| {
            !matches!(e, NetError::Timeout)
        }),
        ("/unknown-encoding", |e: &NetError| {
            !matches!(e, NetError::Timeout)
        }),
        ("/huge", |e: &NetError| matches!(e, NetError::TooLarge)),
        ("/huge-chunked", |e: &NetError| {
            matches!(e, NetError::TooLarge)
        }),
        ("/endless", |e: &NetError| {
            matches!(e, NetError::TooLarge | NetError::Timeout)
        }),
        ("/drip", |e: &NetError| matches!(e, NetError::Timeout)),
        ("/418", |e: &NetError| matches!(e, NetError::Blocked { .. })),
    ];
    for (path, ok) in cases {
        let mut req = Request::get(
            Url::parse(&format!("https://traps.fixture.test{path}")).unwrap(),
            Role::Fetch,
        );
        req.timeout = std::time::Duration::from_secs(4);
        let started = std::time::Instant::now();
        let r = net.get(req).await;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(6),
            "{path}"
        );
        let e = r.expect_err(path);
        assert!(ok(&e), "{path}: {e:?}");
    }
    // Blocked for an hour: the next request to the host is refused before any connection.
    let before = fixture.requests_to("traps.fixture.test").len();
    let again = net
        .get(Request::get(
            Url::parse("https://traps.fixture.test/landing.html").unwrap(),
            Role::Fetch,
        ))
        .await;
    assert!(matches!(again, Err(hae_net::NetError::Blocked { .. })));
    assert_eq!(fixture.requests_to("traps.fixture.test").len(), before);
}
