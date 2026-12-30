//! UPDATE.md §2 to §4 (UP1): the check, against the fake GitHub on loopback. The guards are first.
#![cfg(debug_assertions)]

use std::path::Path;

use hae_config::keys::now;
use hae_fixture_forge::FakeForge;
use hae_host::update::{Refused, Updates};
use serde_json::{Value, json};

/// `[U23]`: the only address a debug build takes.
#[test]
fn the_test_address_is_loopback_or_refused() {
    let state = Path::new("/nonexistent");
    assert!(Updates::at("http://127.0.0.1:4321", state, "0.3.2").is_some());
    for base in [
        "",
        "https://github.com",
        "https://127.0.0.1:4321",
        "http://127.0.0.1",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:+80",
        "http://127.0.0.1:99999",
        "http://127.0.0.1:80/",
        "http://127.0.0.1:80/x",
        "http://127.0.0.1:80@github.com",
        "http://127.0.0.1.example.com:80",
        "http://localhost:80",
        "http://user@127.0.0.1:80",
        " http://127.0.0.1:80",
        "http://127.0.0.1:80\n",
    ] {
        assert!(Updates::at(base, state, "0.3.2").is_none(), "{base:?}");
    }
    // This test program was built without an address and has none in its environment.
    assert!(Updates::here(state, true).is_none());
}

/// U1.
#[test]
fn only_one_file_names_the_release_addresses() {
    fn walk(dir: &Path, found: &mut Vec<String>) {
        for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let names = |needle: &str| text.contains(needle);
                if names("releases/latest")
                    || names("rpribau/Haecceity/releases")
                    || names("githubusercontent.com/rpribau")
                {
                    found.push(path.display().to_string());
                }
            }
        }
    }
    let mut found = Vec::new();
    for package in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap() {
        let package = package.unwrap();
        // The fake GitHub, which serves them on loopback.
        if package.file_name() != "hae-fixture-forge" && package.path().join("src").is_dir() {
            walk(&package.path().join("src"), &mut found);
        }
    }
    assert!(
        found.len() == 1 && found[0].ends_with("hae-host/src/update.rs"),
        "{found:?}"
    );
}

const DAY: u64 = 86_400;

/// A fake GitHub whose newest release is `version`, and a state folder.
async fn github(version: &str) -> (FakeForge, tempfile::TempDir) {
    let forge = FakeForge::start().await;
    let to = format!("https://github.com/rpribau/Haecceity/releases/tag/v{version}");
    forge.with(|s| s.latest = (302, to));
    (forge, tempfile::tempdir().unwrap())
}

fn updates(forge: &FakeForge, state: &Path) -> Updates {
    Updates::at(&forge.url(), state, "0.3.2").unwrap()
}

fn stamp(state: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(state.join("update.json")).unwrap()).unwrap()
}

/// The stamp of a person who was told, asked `days` ago.
fn asked(state: &Path, days: u64, latest: Option<&str>) {
    let then = now() - days * DAY - 5;
    let value = json!({"v": 1, "checked_at": then, "tried_at": then, "answered_at": then, "latest": latest, "told": true});
    std::fs::write(state.join("update.json"), value.to_string()).unwrap();
}

#[tokio::test]
async fn a_newer_release_is_known_after_one_question() {
    let (forge, state) = github("0.3.3").await;
    let u = updates(&forge, state.path());
    asked(state.path(), 2, None);
    assert_eq!(u.known(), None);
    u.check_daily().await;
    assert_eq!(u.known().as_deref(), Some("0.3.3"));
    assert_eq!(
        u.start_lines(),
        ["Haecceity 0.3.3 is out (you have 0.3.2). To update: hae update"]
    );
    assert_eq!(u.doctor(), "0.3.3 is out: run hae update");
    let seen: Vec<_> = (forge.seen().into_iter())
        .map(|s| (s.method, s.uri))
        .collect();
    let one = ("HEAD".into(), "/rpribau/Haecceity/releases/latest".into());
    assert_eq!(seen, [one]);
    // The lock went with the question, and no other file stays.
    let files: Vec<_> = (std::fs::read_dir(state.path()).unwrap())
        .map(|f| f.unwrap().file_name())
        .collect();
    assert_eq!(files, ["update.json"]);
    // After the update the same stamp says nothing.
    let after = Updates::at(&forge.url(), state.path(), "0.3.3").unwrap();
    assert_eq!(after.start_lines(), Vec::<String>::new());
}

/// `[U24]`: a version with a hyphen is no answer.
#[tokio::test]
async fn nobody_is_told_of_a_prerelease() {
    for version in ["0.3.3-prerelease-1", "9.0.0-rc.1"] {
        let (forge, state) = github(version).await;
        let u = updates(&forge, state.path());
        asked(state.path(), 2, None);
        u.check_daily().await;
        assert_eq!((forge.seen().len(), u.known()), (1, None), "{version}");
        assert_eq!(
            u.check_now().await,
            Err(Refused::CouldNotCheck(
                "GitHub answered something unexpected"
            ))
        );
    }
}

#[tokio::test]
async fn an_error_is_never_a_new_version() {
    let good = "https://github.com/rpribau/Haecceity/releases/tag/v9.9.9";
    let unexpected = "GitHub answered something unexpected";
    let too_many = "too many requests from this network, try later";
    for (status, to, why) in [
        (200, good, unexpected),
        (404, good, unexpected),
        (500, good, unexpected),
        (503, good, unexpected),
        (403, good, too_many),
        (429, good, too_many),
        (302, "", unexpected),
        // No release at all.
        (
            302,
            "https://github.com/rpribau/Haecceity/releases",
            unexpected,
        ),
        (
            302,
            "https://github.com/rpribau/Haecceity/releases/tag/v",
            unexpected,
        ),
        (
            302,
            "https://github.com/rpribau/Haecceity/releases/tag/v9.9.9/",
            unexpected,
        ),
        (
            302,
            "https://github.com/rpribau/Haecceity/releases/tag/v9.9.9?x",
            unexpected,
        ),
        (
            302,
            "https://github.com/rpribau/Haecceity/releases/tag/9.9.9",
            unexpected,
        ),
        (
            302,
            "https://github.com/rpribau/Haecceity/releases/tag/v9.9.9%0a",
            unexpected,
        ),
    ] {
        let (forge, state) = github("0.0.0").await;
        forge.with(|s| s.latest = (status, to.to_owned()));
        let u = updates(&forge, state.path());
        asked(state.path(), 2, Some("0.3.4"));
        let answer = u.check_now().await;
        assert_eq!(answer, Err(Refused::CouldNotCheck(why)), "{status} {to}");
        // The last good answer stays.
        assert_eq!(u.known().as_deref(), Some("0.3.4"), "{status} {to}");
    }
}

/// Never followed, and never taken for ours.
#[tokio::test]
async fn a_redirect_to_another_host_is_could_not_check() {
    let (elsewhere, _keep) = github("9.9.9").await;
    let long = format!(
        "https://github.com/rpribau/Haecceity/releases/tag/v{}",
        "9".repeat(300)
    );
    for to in [
        format!("{}/rpribau/Haecceity/releases/tag/v9.9.9", elsewhere.url()),
        "https://evil.example/rpribau/Haecceity/releases/tag/v9.9.9".to_owned(),
        "http://github.com/rpribau/Haecceity/releases/tag/v9.9.9".to_owned(),
        "https://github.com/rpribau/Other/releases/tag/v9.9.9".to_owned(),
        "https://github.com.evil.example/rpribau/Haecceity/releases/tag/v9.9.9".to_owned(),
        "/rpribau/Haecceity/releases/tag/v9.9.9".to_owned(),
        long,
    ] {
        let (forge, state) = github("0.0.0").await;
        forge.with(|s| s.latest = (302, to.clone()));
        let u = updates(&forge, state.path());
        assert!(
            matches!(u.check_now().await, Err(Refused::CouldNotCheck(_))),
            "{to}"
        );
        assert_eq!((u.known(), forge.seen().len()), (None, 1), "{to}");
    }
    assert!(elsewhere.seen().is_empty());
}

/// `[U28]`.
#[tokio::test]
async fn a_failed_check_is_not_shown_as_the_newest_version() {
    let (forge, state) = github("0.3.2").await;
    let u = updates(&forge, state.path());
    assert_eq!(u.doctor(), "not checked yet");
    assert_eq!(u.check_now().await, Ok(None));
    let today = hae_config::keys::date(now());
    assert_eq!(
        u.doctor(),
        format!("0.3.2 is the newest version (checked {today})")
    );
    asked(state.path(), 2, None);
    forge.with(|s| s.latest.0 = 500);
    u.check_daily().await;
    assert_eq!(u.doctor(), format!("could not check (last tried {today})"));
    let s = stamp(state.path());
    assert!(s["answered_at"].as_u64() < s["tried_at"].as_u64(), "{s}");
}

#[tokio::test]
async fn offline_says_nothing() {
    let (forge, state) = github("0.3.3").await;
    let u = updates(&forge, state.path());
    asked(state.path(), 2, None);
    forge.down();
    tokio::task::yield_now().await;
    u.check_daily().await;
    assert_eq!(u.start_lines(), Vec::<String>::new());
    // The attempt counts: the next start does not ask.
    assert!(now() - stamp(state.path())["checked_at"].as_u64().unwrap() < 60);
    let why = Refused::CouldNotCheck("no answer from GitHub");
    assert_eq!(u.check_now().await, Err(why));
}

/// §4, S5 `[U32]`: every byte that is sent, while a forge sign-in for github.com is stored. (The design's name of this
/// test is older than `[U32]`: the version is not sent.)
#[tokio::test]
async fn the_request_carries_only_the_product_and_its_version() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let state = tempfile::tempdir().unwrap();
    let token = hae_forge::auth::StoredToken {
        host: "github.com".to_owned(),
        login: "alice".to_owned(),
        access_token: "gho_planted".to_owned(),
        refresh_token: None,
        expires_at: None,
        refresh_expires_at: None,
        scope: None,
        refused: false,
    };
    // The test's own HOME (scripts/test-home.sh), where `hae` would find it.
    hae_forge::auth::save(&hae_config::data_dir().unwrap(), &token).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let request = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            assert_ne!(socket.read_buf(&mut bytes).await.unwrap(), 0);
        }
        let _ = socket
            .write_all(b"HTTP/1.1 500 x\r\ncontent-length: 0\r\n\r\n")
            .await;
        String::from_utf8(bytes).unwrap()
    });
    let u = Updates::at(&format!("http://{at}"), state.path(), "0.3.2").unwrap();
    assert!(u.check_now().await.is_err());
    let request = request.await.unwrap();
    let mut lines: Vec<_> = request.trim_end().split("\r\n").collect();
    lines[1..].sort_by_key(|l| l.to_lowercase());
    assert_eq!(
        lines,
        [
            "HEAD /rpribau/Haecceity/releases/latest HTTP/1.1",
            "accept: */*",
            &format!("host: {at}"),
            "user-agent: Haecceity",
        ]
    );
}

#[tokio::test]
async fn a_hostile_stamp_is_read_as_no_stamp() {
    let (forge, state) = github("0.3.3").await;
    let u = updates(&forge, state.path());
    let file = state.path().join("update.json");
    let of = |latest: &str| {
        json!({"v": 1, "checked_at": 0, "tried_at": 0, "answered_at": 0, "latest": latest, "told": true}).to_string()
    };
    let mut padded = of("9.9.9");
    padded.push_str(&" ".repeat(1024));
    for text in [
        of("9.9.9\u{1b}[2J"),
        of("9.9.9 https://evil.example"),
        of("9.9.9-x"),
        of(""),
        of("9.9.9").replace("\"v\":1", "\"v\":2"),
        of("9.9.9").replace("\"checked_at\":0", "\"checked_at\":-1"),
        padded,
        "[]".to_owned(),
        "null".to_owned(),
        "\u{0}".to_owned(),
        String::new(),
    ] {
        std::fs::write(&file, &text).unwrap();
        assert_eq!(u.known(), None, "{text:?}");
        assert_eq!(u.doctor(), "not checked yet", "{text:?}");
        // No stamp: no question either.
        u.check_daily().await;
    }
    // A link is not followed, and a folder or a pipe does not hold the start.
    let real = state.path().join("elsewhere.json");
    std::fs::write(&real, of("9.9.9")).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&real, &file).unwrap();
    assert_eq!(u.known(), None);
    assert!(u.tell(), "said, and a stamp of ours is in its place");
    assert!(!file.is_symlink());
    assert_eq!(std::fs::read_to_string(&real).unwrap(), of("9.9.9"));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!((u.known(), u.tell()), (None, false));
    u.check_daily().await;
    assert!(forge.seen().is_empty());
    // A time far ahead is old, not "for ever".
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(
        &file,
        of("0.3.3").replace("\"checked_at\":0", "\"checked_at\":99999999999"),
    )
    .unwrap();
    u.check_daily().await;
    assert_eq!(forge.seen().len(), 1);
}

/// U4, §3 line 4, and the times between.
#[tokio::test]
async fn a_second_start_within_a_day_does_not_ask() {
    let (forge, state) = github("0.3.3").await;
    let u = updates(&forge, state.path());
    // The first start says the sentence, once, and asks nothing.
    u.check_daily().await;
    assert_eq!(u.start_lines(), [hae_host::update::FIRST_START]);
    assert_eq!(u.start_lines(), Vec::<String>::new());
    u.check_daily().await;
    assert_eq!(u.doctor(), "not checked yet");
    assert!(forge.seen().is_empty());
    asked(state.path(), 0, None);
    u.check_daily().await;
    assert!(forge.seen().is_empty());
    asked(state.path(), 1, None);
    u.check_daily().await;
    u.check_daily().await;
    assert_eq!(forge.seen().len(), 1);
    // A person who asked before any front end started was not told yet.
    std::fs::remove_file(state.path().join("update.json")).unwrap();
    assert_eq!(u.check_now().await.unwrap().as_deref(), Some("0.3.3"));
    assert_eq!(u.start_lines().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_starts_at_once_ask_once() {
    let (forge, state) = github("0.3.3").await;
    asked(state.path(), 2, None);
    let starts = (0..8).map(|_| {
        let u = updates(&forge, state.path());
        tokio::spawn(async move { u.check_daily().await })
    });
    futures::future::join_all(starts.collect::<Vec<_>>()).await;
    assert_eq!(forge.seen().len(), 1);
    // The lock of a program that runs keeps the others out; the one of a dead program does not.
    asked(state.path(), 2, None);
    let lock = state.path().join("update.lock");
    let held = std::fs::File::create_new(&lock).unwrap();
    let u = updates(&forge, state.path());
    u.check_daily().await;
    assert_eq!(u.check_now().await, Err(Refused::Running));
    assert_eq!(forge.seen().len(), 1);
    held.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(16 * 60))
        .unwrap();
    u.check_daily().await;
    assert_eq!((forge.seen().len(), lock.exists()), (2, false));
    // T140-003: a new lock is one while the process it names runs, and none once that process is gone.
    std::fs::write(&lock, std::process::id().to_string()).unwrap();
    assert_eq!(u.check_now().await, Err(Refused::Running));
    let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    gone.wait().unwrap();
    std::fs::write(&lock, gone.id().to_string()).unwrap();
    assert!(u.check_now().await.is_ok());
    assert!(!lock.exists());
}
