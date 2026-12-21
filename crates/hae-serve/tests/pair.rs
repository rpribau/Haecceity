//! UI.md §3.2 and the §9.2 row "Pairing secret reused, expired (paused clock), wrong, 9th
//! browser": refused, single use, 5 minutes. Also audit A1 (no cookie) and A3 (20 failures).

mod common;

use std::time::Duration;

use hae_serve::pair::{MAX_TOKENS, SECRET_TTL};
use hae_serve::{PairError, Pairing};

fn is_base64url_43(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tokio::test]
async fn row_pairing_secret_is_single_use() {
    let mut p = Pairing::default();
    let secret = p.new_secret();
    assert!(is_base64url_43(&secret), "{secret}");
    let token = p.pair(&secret).unwrap();
    assert!(is_base64url_43(&token) && token != secret);
    assert_eq!(p.pair(&secret), Err(PairError::NoLink));
    assert!(p.token_live(&token));
}

#[tokio::test(start_paused = true)]
async fn row_pairing_secret_expires_after_5_minutes() {
    let mut p = Pairing::default();
    let secret = p.new_secret();
    tokio::time::advance(SECRET_TTL - Duration::from_secs(1)).await;
    let fresh = p.new_secret();
    tokio::time::advance(SECRET_TTL).await;
    assert_eq!(p.pair(&fresh), Err(PairError::Expired));
    assert_eq!(p.pair(&fresh), Err(PairError::NoLink));
    assert_eq!(SECRET_TTL, Duration::from_secs(300));
    // just inside the window it works
    let late = p.new_secret();
    tokio::time::advance(SECRET_TTL - Duration::from_millis(1)).await;
    assert!(p.pair(&late).is_ok());
    let _ = secret;
}

#[tokio::test]
async fn row_pairing_secret_wrong_is_refused_and_a_new_link_voids_the_old() {
    let mut p = Pairing::default();
    let old = p.new_secret();
    assert_eq!(p.pair("x"), Err(PairError::Wrong));
    assert_eq!(p.pair(""), Err(PairError::Wrong));
    // same length, one character off
    let mut near = old.clone().into_bytes();
    near[42] = if near[42] == b'A' { b'B' } else { b'A' };
    assert_eq!(
        p.pair(&String::from_utf8(near).unwrap()),
        Err(PairError::Wrong)
    );
    let new = p.new_secret();
    assert_eq!(p.pair(&old), Err(PairError::Wrong));
    assert!(p.pair(&new).is_ok());
}

#[tokio::test]
async fn row_pairing_ninth_browser_is_refused() {
    let mut p = Pairing::default();
    for _ in 0..MAX_TOKENS {
        let secret = p.new_secret();
        p.pair(&secret).unwrap();
    }
    assert_eq!(p.tokens(), 8);
    let secret = p.new_secret();
    assert_eq!(p.pair(&secret), Err(PairError::TooManyTokens));
    assert_eq!(p.tokens(), 8);
}

/// T44-006 (owner's decision, 2026-12-19; was `twenty_failed_attempts_void_the_link_and_say_so`):
/// failed attempts never void the live link; the right secret still pairs after 25 wrong ones.
#[tokio::test]
async fn failed_attempts_never_void_the_link() {
    let s = common::start().await;
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap().to_owned();
    for _ in 0..25 {
        assert_eq!(s.pair("wrong-secret").await.status, 403);
        // stay under the per-second limit: this row is about failures, not the rate
        tokio::time::sleep(Duration::from_millis(110)).await;
    }
    let r = s.pair(&secret).await;
    assert_eq!(r.status, 200, "the link must still be live: {}", r.body);
    let notices = s.notices().join("\n");
    assert!(!notices.contains("voided"), "{notices}");
}

#[tokio::test]
async fn pairing_over_http_returns_a_token_and_no_cookie_and_tells_the_terminal() {
    let s = common::start().await;
    let link = s.server.new_link();
    assert!(
        link.starts_with(&format!("{}/#pair=", s.origin())),
        "{link}"
    );
    let secret = link.split("#pair=").nth(1).unwrap().to_owned();
    let r = s.pair(&secret).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.header("set-cookie").is_none());
    assert_eq!(r.header("cache-control"), Some("no-store"));
    let token = serde_json::from_str::<serde_json::Value>(&r.body).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(is_base64url_43(&token));
    let notices = s.notices().join("\n");
    assert!(
        notices.contains("paired a browser (TestBrowser/1.0)"),
        "{notices}"
    );
    // the terminal lines never carry the secret or the token
    assert!(!notices.contains(&secret) && !notices.contains(&token));
    // every refusal reads the same (no oracle)
    let again = s.pair(&secret).await;
    let wrong = s.pair("nope").await;
    assert_eq!((again.status, &again.body), (wrong.status, &wrong.body));
}

#[tokio::test]
async fn the_user_agent_in_the_notice_is_escaped_and_cut() {
    let s = common::start().await;
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap();
    let body = serde_json::json!({ "secret": secret }).to_string();
    let agent = format!("Evil\u{1b}[2J\u{202e}{}", "x".repeat(300));
    let r = s
        .send(&format!(
            "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Type: application/json\r\n\
             User-Agent: {agent}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            s.host(),
            s.origin(),
            body.len()
        ))
        .await;
    // a header with control bytes may be refused by the HTTP layer; either way nothing raw is printed
    let notices = s.notices().join("\n");
    assert!(
        !notices.contains('\u{1b}') && !notices.contains('\u{202e}'),
        "{notices:?}"
    );
    if r.status == 200 {
        let line = notices.lines().next().unwrap();
        let inside = line.split_once('(').unwrap().1.rsplit_once(')').unwrap().0;
        assert!(inside.chars().count() <= 120, "{inside}");
    }
}
