//! T140 (test-UP3): the security round of the update notice (docs/design/UPDATE.md §6). The answer of the repository is
//! hostile: these answers are raw bytes from a listener on loopback, which the fake GitHub cannot send (bidi and control
//! characters, two `Location` lines, a body on `HEAD`, a server that never answers). Nothing here leaves the machine.
#![cfg(debug_assertions)]

use std::path::Path;
use std::time::{Duration, Instant};

use hae_config::keys::now;
use hae_host::update::{Refused, Updates};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const GOOD: &str = "https://github.com/rpribau/Haecceity/releases/tag/v9.9.9";
const UNEXPECTED: &str = "GitHub answered something unexpected";
const NO_ANSWER: &str = "no answer from GitHub";

/// What a connection does after the request's head was read.
#[derive(Clone)]
enum Then {
    /// Writes these bytes and closes.
    Say(Vec<u8>),
    /// Writes these bytes, then one byte more every 100 ms, for ever.
    Drip(Vec<u8>),
    /// Says nothing and keeps the connection open.
    Hang,
}

/// A listener on loopback that answers every connection with `then`; the heads of the requests it read.
async fn raw(then: Then) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = heads.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (then, seen) = (then.clone(), seen.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") {
                    match socket.read_buf(&mut bytes).await {
                        Ok(1..) => {}
                        _ => return,
                    }
                }
                seen.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&bytes).into_owned());
                match then {
                    Then::Say(answer) => {
                        let _ = socket.write_all(&answer).await;
                        let _ = socket.shutdown().await;
                    }
                    Then::Drip(head) => {
                        if socket.write_all(&head).await.is_err() {
                            return;
                        }
                        while socket.write_all(b"x").await.is_ok() {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    }
                    Then::Hang => {
                        let mut rest = [0; 64];
                        while let Ok(1..) = socket.read(&mut rest).await {}
                    }
                }
            });
        }
    });
    (base, heads)
}

/// A redirect whose one `Location` line is `to`, bytes as they are.
fn redirect(status: &str, to: &[u8]) -> Vec<u8> {
    let mut answer = format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nlocation: ").into_bytes();
    answer.extend_from_slice(to);
    answer.extend_from_slice(b"\r\n\r\n");
    answer
}

/// The stamp of a person who was told, asked two days ago, who knew of `latest`.
fn told(state: &Path, latest: Option<&str>) {
    let then = now() - 2 * 86_400;
    let value = json!({"v": 1, "checked_at": then, "tried_at": then, "answered_at": then, "latest": latest, "told": true});
    std::fs::write(state.join("update.json"), value.to_string()).unwrap();
}

/// §4: a version in a `Location` is three numbers and nothing around them. A bidi or control character, a shell's
/// metacharacter, a path, a second number or a number no `u64` holds is "could not check", and the last good version
/// stays. Two `Location` lines: the first is the answer.
#[tokio::test]
async fn t140_a_hostile_location_is_never_a_version() {
    let mut hostile: Vec<Vec<u8>> = [
        "\u{202e}9.9.9",
        "9.9.9\u{202e}",
        "9.9.\u{2066}9",
        "\u{ff19}.9.9",
        "9.9.9;id",
        "9.9.9$(id)",
        "9.9.9`id`",
        "9.9.9|sh",
        "9.9.9&&true",
        "9.9.9'",
        "9.9.9\"",
        "9.9.9%0a",
        "9.9.9%2f..%2f..",
        "9.9.9 9.9.10",
        "9.9.9#x",
        "9.9.9/../../../../x",
        "9.9.9.9",
        "09.9.9",
        "99999999999999999999.0.0",
        "9.9.9-rc.1",
        "9.9.9+x",
        "-9.9.9",
        "9.9.9\u{0}",
    ]
    .iter()
    .map(|tail| format!("{}{tail}", &GOOD[..GOOD.len() - 5]).into_bytes())
    .collect();
    // Raw bytes no `str` holds, and an escape sequence of a terminal.
    for tail in [
        &b"\xff9.9.9"[..],
        b"9.9.9\x1b[2J",
        b"9.9.9\x07",
        b"9.9.9\x7f",
    ] {
        let mut to = GOOD.as_bytes()[..GOOD.len() - 5].to_vec();
        to.extend_from_slice(tail);
        hostile.push(to);
    }
    // Another spelling of the host or of the path is another answer.
    for base in [
        "HTTPS://GITHUB.COM",
        "https://github.com:443",
        "https://user@github.com",
        "https://github.com.",
        "https://github.com/",
    ] {
        hostile.push(format!("{base}/rpribau/Haecceity/releases/tag/v9.9.9").into_bytes());
    }
    for to in hostile {
        let (base, heads) = raw(Then::Say(redirect("302 Found", &to))).await;
        let state = tempfile::tempdir().unwrap();
        told(state.path(), Some("0.3.4"));
        let u = Updates::at(&base, state.path(), "0.3.2").unwrap();
        let shown = String::from_utf8_lossy(&to).into_owned();
        let answer = u.check_now().await;
        assert!(
            matches!(answer, Err(Refused::CouldNotCheck(UNEXPECTED | NO_ANSWER))),
            "{shown:?}: {answer:?}"
        );
        assert_eq!(u.known().as_deref(), Some("0.3.4"), "{shown:?}");
        assert_eq!(heads.lock().unwrap().len(), 1, "{shown:?}");
        let text = std::fs::read_to_string(state.path().join("update.json")).unwrap();
        assert!(!text.contains("9.9.9"), "{shown:?}: {text}");
    }
    // Two `Location` lines: the first one counts, whichever is ours.
    for (first, second, known) in [
        (
            "https://evil.example/rpribau/Haecceity/releases/tag/v9.9.9",
            GOOD,
            None,
        ),
        (
            GOOD,
            "https://evil.example/rpribau/Haecceity/releases/tag/v8.8.8",
            Some("9.9.9"),
        ),
    ] {
        let answer = format!(
            "HTTP/1.1 302 Found\r\ncontent-length: 0\r\nlocation: {first}\r\nlocation: {second}\r\n\r\n"
        );
        let (base, _) = raw(Then::Say(answer.into_bytes())).await;
        let state = tempfile::tempdir().unwrap();
        told(state.path(), None);
        let u = Updates::at(&base, state.path(), "0.3.2").unwrap();
        let _ = u.check_now().await;
        assert_eq!(u.known().as_deref(), known, "{first} {second}");
    }
}

/// §4 limits: a server that never answers, and one that sends its head a byte at a time, end as "no answer" within the
/// ten seconds of the design; the start is not held for it (U5: `check_daily` runs behind the first frame).
#[tokio::test]
async fn t140_a_slow_answer_is_no_answer_within_ten_seconds() {
    let head = redirect("302 Found", GOOD.as_bytes());
    for then in [Then::Hang, Then::Drip(head[..20].to_vec())] {
        let (base, heads) = raw(then).await;
        let state = tempfile::tempdir().unwrap();
        told(state.path(), None);
        let u = Updates::at(&base, state.path(), "0.3.2").unwrap();
        let start = Instant::now();
        assert_eq!(u.check_now().await, Err(Refused::CouldNotCheck(NO_ANSWER)));
        let took = start.elapsed();
        assert!(
            took >= Duration::from_secs(9) && took < Duration::from_secs(13),
            "{took:?}"
        );
        assert_eq!(heads.lock().unwrap().len(), 1);
        assert_eq!(u.known(), None);
    }
}

/// §4 `[U24]`: no body is read. A `HEAD` answer that says a gigabyte follows and then drips it, or whose head is
/// followed by bytes, is read for its one header and closed at once.
#[tokio::test]
async fn t140_no_body_is_read_where_none_is_wanted() {
    for head in [
        format!("HTTP/1.1 302 Found\r\nlocation: {GOOD}\r\ncontent-length: 1000000000\r\n\r\n"),
        format!(
            "HTTP/1.1 302 Found\r\nlocation: {GOOD}\r\ntransfer-encoding: chunked\r\n\r\n10000000\r\n"
        ),
    ] {
        let (base, _) = raw(Then::Drip(head.into_bytes())).await;
        let state = tempfile::tempdir().unwrap();
        told(state.path(), None);
        let u = Updates::at(&base, state.path(), "0.3.2").unwrap();
        let start = Instant::now();
        assert_eq!(u.check_now().await, Ok(Some("9.9.9".to_owned())));
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{:?}",
            start.elapsed()
        );
    }
    // A head of a megabyte is no answer, not a hang and not a version.
    let mut big = format!("HTTP/1.1 302 Found\r\nlocation: {GOOD}\r\n").into_bytes();
    for n in 0..4096 {
        big.extend_from_slice(format!("x-{n}: {}\r\n", "y".repeat(256)).as_bytes());
    }
    big.extend_from_slice(b"content-length: 0\r\n\r\n");
    let (base, _) = raw(Then::Say(big)).await;
    let state = tempfile::tempdir().unwrap();
    told(state.path(), None);
    let u = Updates::at(&base, state.path(), "0.3.2").unwrap();
    let start = Instant::now();
    assert!(matches!(
        u.check_now().await,
        Err(Refused::CouldNotCheck(_))
    ));
    assert!(start.elapsed() < Duration::from_secs(11));
    assert_eq!(u.known(), None);
}

/// §3 line 5, §7.3 (attack 5): a stamp a program planted cannot make Haecceity ask at every start. The attempt is
/// written before the question, and a state folder that cannot be written asks nothing at all.
#[tokio::test]
async fn t140_a_planted_stamp_cannot_make_it_ask_at_every_start() {
    let (base, heads) = raw(Then::Say(redirect("302 Found", GOOD.as_bytes()))).await;
    let state = tempfile::tempdir().unwrap();
    let file = state.path().join("update.json");
    for checked_at in [0, u64::MAX / 2, now() + 3 * 86_400] {
        let stamp = json!({"v": 1, "checked_at": checked_at, "tried_at": null, "answered_at": null, "latest": null, "told": true});
        std::fs::write(&file, stamp.to_string()).unwrap();
        for _ in 0..5 {
            Updates::at(&base, state.path(), "0.3.2")
                .unwrap()
                .check_daily()
                .await;
        }
    }
    assert_eq!(
        heads.lock().unwrap().len(),
        3,
        "once for each planted stamp"
    );
    // The folder of state cannot be written: not one question, however due the stamp says it is.
    told(state.path(), None);
    let mut read_only = std::fs::metadata(state.path()).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut read_only, 0o500);
    std::fs::set_permissions(state.path(), read_only).unwrap();
    for _ in 0..5 {
        Updates::at(&base, state.path(), "0.3.2")
            .unwrap()
            .check_daily()
            .await;
    }
    let mut writable = std::fs::metadata(state.path()).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut writable, 0o700);
    std::fs::set_permissions(state.path(), writable).unwrap();
    assert_eq!(heads.lock().unwrap().len(), 3);
}
