//! UI.md §3.3 "Every request", one test per row, and the §9.2 Rust rows on `Host` (DNS
//! rebinding) and `Origin`. A real server on a free port; raw HTTP so every header is ours.

mod common;

use common::start;

const HEADERS: &[&str] = &[
    "content-security-policy",
    "x-frame-options",
    "x-content-type-options",
    "referrer-policy",
    "cross-origin-opener-policy",
    "cross-origin-resource-policy",
    "permissions-policy",
];

#[tokio::test]
async fn row_host_must_be_exactly_127_0_0_1_port_dns_rebinding_is_421() {
    let s = start().await;
    let port = s.port;
    for host in [
        format!("evil.example:{port}"),
        format!("127.0.0.1.nip.io:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
        "127.0.0.1".to_owned(),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        format!("127.0.0.1:{port}.evil.example"),
        format!("0x7f000001:{port}"),
    ] {
        let r = s
            .send(&format!(
                "GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
            ))
            .await;
        assert_eq!(r.status, 421, "Host {host:?}");
        assert_eq!(r.body, format!("open http://127.0.0.1:{port}\n"));
    }
    // no Host at all, and two of them
    let r = s.send("GET / HTTP/1.0\r\n\r\n").await;
    assert_eq!(r.status, 421);
    let r = s
        .send(&format!(
            "GET / HTTP/1.1\r\nHost: {0}\r\nHost: {0}\r\nConnection: close\r\n\r\n",
            s.host()
        ))
        .await;
    assert!(r.status == 421 || r.status == 400, "{}", r.status);
    // the canonical one is served
    assert_eq!(s.get("/", "").await.status, 200);
}

#[tokio::test]
async fn row_origin_on_pair_and_ws_must_be_exact_else_403() {
    let s = start().await;
    let port = s.port;
    let bad = [
        None,
        Some("null".to_owned()),
        Some(format!("http://127.0.0.1:{port}.evil.example")),
        Some(format!("http://127.0.0.1:{}", port.wrapping_add(1))),
        Some(format!("https://127.0.0.1:{port}")),
        Some(format!("http://localhost:{port}")),
        Some(format!("http://127.0.0.1:{port}/")),
        Some(format!("http://127.0.0.1:{port}@evil.example")),
        Some("http://127.0.0.1".to_owned()),
    ];
    for origin in &bad {
        let line = origin
            .as_ref()
            .map_or(String::new(), |o| format!("Origin: {o}\r\n"));
        let body = r#"{"secret":"x"}"#;
        let pair = s
            .send(&format!(
                "POST /pair HTTP/1.1\r\nHost: {}\r\n{line}Content-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                s.host(),
                body.len()
            ))
            .await;
        assert_eq!(pair.status, 403, "/pair with {origin:?}");
        let ws = s
            .send(&format!(
                "GET /ws HTTP/1.1\r\nHost: {}\r\n{line}Connection: Upgrade\r\nUpgrade: websocket\r\n\
                 Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
                s.host()
            ))
            .await;
        assert_eq!(ws.status, 403, "/ws with {origin:?}");
    }
    // any other request that carries a foreign Origin is refused too (fail closed)
    let r = s.get("/", "Origin: http://evil.example\r\n").await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn row_sec_fetch_site_when_present() {
    let s = start().await;
    for site in ["cross-site", "same-site", "none", "weird"] {
        let r = s
            .send(&format!(
                "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: {site}\r\n\
                 Content-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                s.host(),
                s.origin()
            ))
            .await;
        assert_eq!(r.status, 403, "/pair with {site}");
    }
    for site in ["cross-site", "same-site"] {
        let r = s.get("/", &format!("Sec-Fetch-Site: {site}\r\n")).await;
        assert_eq!(r.status, 403, "GET / with {site}");
    }
    for site in ["same-origin", "none"] {
        let r = s.get("/", &format!("Sec-Fetch-Site: {site}\r\n")).await;
        assert_eq!(r.status, 200, "GET / with {site}");
    }
}

/// T113-002: `--open` hands the browser a local file, from which the page's address is cross-site.
/// Of every cross-site request only a tab's own visit to the bare page is answered, with what
/// anybody on this machine gets.
#[tokio::test]
async fn a_cross_site_navigation_gets_the_page_only_at_the_bare_root() {
    let s = start().await;
    let page = s.get("/", "").await;
    let mut served = 0;
    for site in ["cross-site", "same-site", "weird"] {
        for method in ["GET", "HEAD", "POST"] {
            for path in [
                "/",
                "/?",
                "/?session=x",
                "/index.html",
                "/licenses.txt",
                "/pair",
                "/ws",
            ] {
                for mode in ["navigate", "no-cors", "cors", "websocket", ""] {
                    for dest in ["document", "iframe", "empty", "script", ""] {
                        let line = |name: &str, value: &str| match value {
                            "" => String::new(),
                            _ => format!("Sec-Fetch-{name}: {value}\r\n"),
                        };
                        let what = format!("{method} {path} {site} {mode:?} {dest:?}");
                        let r = s
                            .send(&format!(
                                "{method} {path} HTTP/1.1\r\nHost: {}\r\n{}{}{}\
                                 Connection: close\r\n\r\n",
                                s.host(),
                                line("Site", site),
                                line("Mode", mode),
                                line("Dest", dest),
                            ))
                            .await;
                        let the_one = (site, method, path, mode, dest)
                            == ("cross-site", "GET", "/", "navigate", "document");
                        assert_eq!(r.status, if the_one { 200 } else { 403 }, "{what}");
                        if the_one {
                            assert_eq!(r.body, page.body);
                            assert_eq!(r.header("x-frame-options"), Some("DENY"));
                            assert_eq!(r.header("cross-origin-opener-policy"), Some("same-origin"));
                            served += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(served, 1);
    // The other checks come first, whatever it says of itself.
    let visit =
        "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n";
    for origin in ["http://evil.example", "null"] {
        let r = s.get("/", &format!("{visit}Origin: {origin}\r\n")).await;
        assert_eq!(r.status, 403, "{origin}");
    }
    let r = s
        .send(&format!(
            "GET / HTTP/1.1\r\nHost: evil.example:{}\r\n{visit}Connection: close\r\n\r\n",
            s.port
        ))
        .await;
    assert_eq!(r.status, 421);
}

/// T113-002: the new case is not theirs, also with everything else right: the live secret, the
/// exact origin, a navigation's headers.
#[tokio::test]
async fn pair_and_ws_still_refuse_cross_site() {
    let s = start().await;
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap();
    let body = serde_json::json!({ "secret": secret }).to_string();
    let visit = "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n";
    for site in ["cross-site", "same-site", "none"] {
        let r = s
            .send(&format!(
                "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: {site}\r\n{visit}\
                 Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                s.host(),
                s.origin(),
                body.len()
            ))
            .await;
        assert_eq!(r.status, 403, "/pair with {site}");
        let r = s
            .send(&format!(
                "GET /ws HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: {site}\r\n{visit}\
                 Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
                s.host(),
                s.origin()
            ))
            .await;
        assert_eq!(r.status, 403, "/ws with {site}");
    }
    // None of them used the secret up.
    assert_eq!(s.pair(secret).await.status, 200);
}

#[tokio::test]
async fn row_cors_never_sent_and_options_is_405() {
    let s = start().await;
    let r = s
        .send(&format!(
            "OPTIONS /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\n\
             Access-Control-Request-Method: POST\r\nConnection: close\r\n\r\n",
            s.host(),
            s.origin()
        ))
        .await;
    assert_eq!(r.status, 405);
    for r in [
        r,
        s.get("/", "").await,
        s.get("/nope", "").await,
        s.pair("wrong").await,
    ] {
        assert!(
            r.headers
                .iter()
                .all(|(k, _)| !k.starts_with("access-control-")),
            "{:?}",
            r.headers
        );
    }
}

#[tokio::test]
async fn row_static_files_only_index_and_assets() {
    let s = start().await;
    let index = s.get("/", "").await;
    assert_eq!(index.status, 200);
    assert_eq!(
        index.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(index.header("cache-control"), Some("no-store"));
    let html = index.body.clone();
    let js = html
        .split("src=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap();
    let asset = s.get(js, "").await;
    assert_eq!(asset.status, 200, "{js}");
    assert_eq!(
        asset.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        asset.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    for path in [
        "/index.html",
        "/terminal.html",
        "/BUILD.json",
        "/THIRD-PARTY.json",
        "/THIRD-PARTY-NOTICES.txt",
        "/assets/../BUILD.json",
        "/assets/%2e%2e/BUILD.json",
        "/assets/",
        "/assets/missing.js",
        "/../Cargo.toml",
        "/etc/passwd",
    ] {
        assert_eq!(s.get(path, "").await.status, 404, "{path}");
    }
    let post = s
        .send(&format!(
            "POST / HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            s.host()
        ))
        .await;
    assert_eq!(post.status, 405);
}

/// UI.md §8 "How": the notices are served at `/licenses.txt`, same origin, plain text, with the
/// headers and the `Host`/`Origin` rules of every route.
#[tokio::test]
async fn row_licences_the_notices_are_served_at_licenses_txt() {
    let s = start().await;
    let notices = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web/THIRD-PARTY-NOTICES.txt"),
    )
    .unwrap();
    let r = s.get("/licenses.txt", "").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/plain; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-cache"));
    assert_eq!(r.body, notices);
    for name in HEADERS {
        assert!(r.header(name).is_some(), "{name} missing");
    }
    assert!(r.header("access-control-allow-origin").is_none());
    // A tab opened from the page (same-origin) or typed (none) gets it; another site does not.
    let own = format!("Origin: http://127.0.0.1:{}\r\n", s.port);
    assert_eq!(s.get("/licenses.txt", &own).await.status, 200);
    assert_eq!(
        s.get("/licenses.txt", "Sec-Fetch-Site: none\r\n")
            .await
            .status,
        200
    );
    let foreign = s
        .get("/licenses.txt", "Origin: http://evil.example\r\n")
        .await;
    assert_eq!(foreign.status, 403);
    let cross = s
        .get("/licenses.txt", "Sec-Fetch-Site: cross-site\r\n")
        .await;
    assert_eq!(cross.status, 403);
    let rebound = s
        .send("GET /licenses.txt HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n")
        .await;
    assert_eq!(rebound.status, 421);
    // Only under that name: the bundle's own file names stay unserved.
    assert_eq!(s.get("/THIRD-PARTY-NOTICES.txt", "").await.status, 404);
    assert_eq!(s.get("/licenses.txt/", "").await.status, 404);
}

#[tokio::test]
async fn row_headers_on_every_response() {
    let s = start().await;
    let csp = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self' ws://127.0.0.1:{}; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'; require-trusted-types-for 'script'; frame-src 'self'",
        s.port
    );
    let replies = [
        s.get("/", "").await,
        s.get("/missing", "").await,
        s.send("GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n")
            .await,
        s.get("/", "Origin: http://evil.example\r\n").await,
        s.pair("wrong").await,
        s.send(&format!(
            "OPTIONS / HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            s.host()
        ))
        .await,
    ];
    for r in &replies {
        for name in HEADERS {
            assert!(r.header(name).is_some(), "{name} missing on {}", r.status);
        }
        assert_eq!(r.header("content-security-policy"), Some(csp.as_str()));
        assert_eq!(r.header("x-frame-options"), Some("DENY"));
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
        assert!(r.header("set-cookie").is_none());
    }
}

/// TERMINAL-PANE.md §12.2, R4: one response of the server lets itself be framed, by this origin.
#[tokio::test]
async fn the_frame_has_its_own_policy_and_every_other_response_keeps_deny() {
    let s = start().await;
    let frame = s
        .get("/terminal-frame", "Sec-Fetch-Site: same-origin\r\n")
        .await;
    assert_eq!(frame.status, 200);
    assert_eq!(
        frame.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(frame.header("cache-control"), Some("no-cache"));
    assert_eq!(
        frame.header("content-security-policy"),
        Some(
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
             font-src 'self'; connect-src 'none'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'self'; require-trusted-types-for 'script'"
        )
    );
    assert_eq!(frame.header("x-frame-options"), Some("SAMEORIGIN"));
    // the rest is what every response has
    let page = s.get("/", "").await;
    for name in &HEADERS[2..] {
        assert!(frame.header(name).is_some(), "{name}");
        assert_eq!(frame.header(name), page.header(name), "{name}");
    }
    let refused = |head: &str| format!("GET /terminal-frame HTTP/1.1\r\n{head}\r\n");
    let others = [
        page,
        s.get("/licenses.txt", "").await,
        s.get("/missing", "").await,
        s.get("/terminal-frame/", "").await,
        s.get("/terminal.html", "").await,
        s.pair("wrong").await,
        // refusals at the frame's own path
        s.send(&refused("Host: evil.example\r\nConnection: close\r\n"))
            .await,
        s.get("/terminal-frame", "Origin: http://evil.example\r\n")
            .await,
        s.get("/terminal-frame", "Sec-Fetch-Site: cross-site\r\n")
            .await,
        s.send(&format!(
            "POST /terminal-frame HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            s.host()
        ))
        .await,
    ];
    for (i, r) in others.iter().enumerate() {
        assert!(i < 2 || r.status >= 400, "{i}: {}", r.status);
        assert_eq!(r.header("x-frame-options"), Some("DENY"), "{i}");
        let csp = r.header("content-security-policy").unwrap();
        assert!(csp.contains("frame-ancestors 'none'"), "{i}: {csp}");
        assert!(!csp.contains("unsafe-inline"), "{i}: {csp}");
    }
}

#[tokio::test]
async fn the_page_may_frame_only_itself() {
    let s = start().await;
    let page = s.get("/", "").await;
    let csp = page.header("content-security-policy").unwrap();
    let framed: Vec<&str> = (csp.split(';').map(str::trim))
        .filter(|d| d.starts_with("frame-src") || d.starts_with("child-src"))
        .collect();
    assert_eq!(framed, ["frame-src 'self'"], "{csp}");
}

#[tokio::test]
async fn pair_body_size_and_type_are_limited() {
    let s = start().await;
    let big = format!(r#"{{"secret":"{}"}}"#, "a".repeat(4096));
    let r = s
        .send(&format!(
            "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{big}",
            s.host(),
            s.origin(),
            big.len()
        ))
        .await;
    assert_eq!(r.status, 413);
    let r = s
        .send(&format!(
            "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Type: text/plain\r\n\
             Content-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            s.host(),
            s.origin()
        ))
        .await;
    assert_eq!(r.status, 415);
}

#[tokio::test]
async fn pair_requests_are_rate_limited() {
    let s = start().await;
    let mut limited = 0;
    for _ in 0..hae_serve::http::PAIR_PER_SECOND + 5 {
        if s.pair("wrong").await.status == 429 {
            limited += 1;
        }
    }
    assert!(limited >= 1, "no 429 after a burst");
}

/// `connect-src` matching of CSP Level 3 for the source expressions this server may send:
/// `'self'` (same scheme, host and port, and `ws`/`wss` to the same host and port, CSP3
/// §6.7.2.8) and an exact `scheme://host:port`. Anything else in the list fails the test.
fn connect_allowed(sources: &[&str], page_origin: &str, url: &str) -> bool {
    let (page_scheme, page_rest) = page_origin.split_once("://").unwrap();
    let (scheme, rest) = url.split_once("://").unwrap();
    let authority = rest.split('/').next().unwrap();
    sources.iter().any(|source| match *source {
        "'self'" => {
            authority == page_rest
                && (scheme == page_scheme
                    || (page_scheme == "http" && scheme == "ws")
                    || (page_scheme == "https" && scheme == "wss"))
        }
        exact => {
            let (s, a) = exact
                .split_once("://")
                .expect("only exact origins are allowed");
            assert!(
                !a.contains('*') && !a.contains('/'),
                "a wide source: {exact}"
            );
            s == scheme && a == authority
        }
    })
}

#[tokio::test]
async fn csp_connect_src_allows_pair_and_the_socket_and_blocks_every_other_origin() {
    let s = start().await;
    let index = s.get("/", "").await;
    let csp = index.header("content-security-policy").unwrap().to_owned();
    for forbidden in [
        "'unsafe-inline'",
        "'unsafe-eval'",
        "'unsafe-hashes'",
        "*",
        "http:",
        "https:",
        "ws:",
        "wss:",
        "blob:",
    ] {
        let wide = csp.split(';').any(|d| {
            let words: Vec<&str> = d.split_whitespace().skip(1).collect();
            words.contains(&forbidden)
        });
        assert!(!wide, "{forbidden} in {csp}");
    }
    let connect: Vec<&str> = csp
        .split(';')
        .map(str::trim)
        .find_map(|d| d.strip_prefix("connect-src "))
        .unwrap()
        .split_whitespace()
        .collect();
    let ws = format!("ws://127.0.0.1:{}", s.port);
    assert_eq!(connect, ["'self'", ws.as_str()], "{csp}");
    let origin = s.origin();
    let port = s.port;
    // what the page needs
    for url in [format!("{origin}/pair"), format!("{ws}/ws")] {
        assert!(connect_allowed(&connect, &origin, &url), "{url} blocked");
    }
    // every other origin
    for url in [
        format!("http://127.0.0.1:{}/pair", port.wrapping_add(1)),
        format!("ws://127.0.0.1:{}/ws", port.wrapping_add(1)),
        format!("http://localhost:{port}/pair"),
        format!("ws://localhost:{port}/ws"),
        format!("https://127.0.0.1:{port}/pair"),
        format!("wss://127.0.0.1:{port}/ws"),
        "http://evil.example/x".to_owned(),
        "https://api.nvidia.com/v1".to_owned(),
        format!("http://127.0.0.1.nip.io:{port}/"),
    ] {
        assert!(!connect_allowed(&connect, &origin, &url), "{url} allowed");
    }
    // and /pair works under that header: the reply carries the same policy
    let link = s.server.new_link();
    let reply = s.pair(link.split("#pair=").nth(1).unwrap()).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.header("content-security-policy"), Some(csp.as_str()));
}
