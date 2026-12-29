//! DA2a with a real window, for a person or DA7's job to run: it opens on the screen for some
//! seconds, without the focus, and closes itself.
//! `cargo test -p hae-app --test window -- --ignored`
#![cfg(target_os = "macos")]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Stands for the engine: logs every line, answers `initialize`, ends on `bye` or with its channel.
const ENGINE: &str = r#"#!/bin/sh
echo start $(date +%s) >>"$LOG"
while IFS= read -r line; do
  printf '%s\n' "$line" >>"$LOG"
  case $line in
  *initialize*) echo '{"id":1,"result":{"server":{"version":"VERSION"},"project":{"name":"tamarind"}}}' ;;
  *bye*) echo 'last words' >&2; break ;;
  esac
done
echo end $(date +%s) >>"$LOG"
"#;

/// Runs in the page, under its policy, as the page's own script would.
const PAGE: &str = r#"(async () => {
  const say = (o) => window.ipc.postMessage('w' + JSON.stringify(o));
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const tried = async (f) => { try { await f(); return 'open'; } catch { return 'refused'; } };
  const begin = async () => {
    say({ id: 1, method: 'initialize' });
    const answer = await fetch('/rx');
    return answer.status + ((await answer.text()).includes('tamarind') ? ' hello' : ' ?');
  };
  if (!sessionStorage.again) for (const to of ['OTHER/opened', 'file:///etc/passwd', 'hae://app/?second']) window.open(to);
  if (sessionStorage.again) return say({ last: await begin() });
  const out = { hello: await begin(), secure: isSecureContext, clipboard: !!navigator.clipboard };
  out.light = localStorage['hae.theme'] === 'light' && matchMedia('(prefers-color-scheme: light)').matches;
  out.fetch = await tried(() => fetch('OTHER/fetch'));
  out.eval = await tried(() => eval('1'));
  out.running = (await fetch('/start', { method: 'POST' })).status;
  out.file = (await fetch('/BUILD.json')).status;
  location.href = 'OTHER/navigate';
  await sleep(500);
  out.here = location.href;
  say({ bye: 1 });
  let end;
  do end = await fetch('/rx'); while (end.status === 200);
  out.end = end.status + ' ' + (await end.text());
  out.started = (await fetch('/start', { method: 'POST' })).status;
  out.again = await begin();
  say(out);
  sessionStorage.again = 1;
  location.reload();
})()"#;

#[test]
#[ignore = "opens a window"]
fn the_page_talks_to_its_engine_and_never_leaves_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let run = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // The window takes the `hae` beside it.
    std::fs::copy(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    run(&at("hae"), &ENGINE.replace("VERSION", hae_app::VERSION));
    run(
        &at("opener"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >>\"$LOG.opened\"\n",
    );
    // macOS checks a new program at its first start, for seconds: not in the time that counts.
    let first = ["hae", "opener", "hae-app"].map(|name| {
        let mut command = Command::new(at(name));
        command.arg("--version").env("LOG", "/dev/null");
        std::thread::spawn(move || command.stdin(Stdio::null()).output().unwrap())
    });
    for started in first {
        started.join().unwrap();
    }
    hae_app::settings::keep_theme(
        &at("home/.local/state/hae"),
        hae_app::settings::Theme::Light,
    )
    .unwrap();
    // A server nobody may reach.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let address = format!("http://{}", other.local_addr().unwrap());

    let mut window = Command::new(at("hae-app"))
        .arg(folder.path())
        .env("HOME", at("home"))
        .env("LOG", at("log"))
        .env("HAE_TEST_OPENER", at("opener"))
        .env("HAE_TEST_PAGE_SCRIPT", PAGE.replace("OTHER", &address))
        .env("HAE_APP_MEASURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let log = || std::fs::read_to_string(at("log")).unwrap_or_default();
    let until = |done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    until(&|| log().contains("\"last\""));
    // Its engine sees the window die and ends.
    window.kill().unwrap();
    window.wait().unwrap();
    until(&|| log().matches("\nend").count() >= 3);

    let log = log();
    println!("{log}");
    let out: Value = log
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .find(|v: &Value| v.get("again").is_some())
        .unwrap_or_else(|| panic!("no report: {log}"));
    for (key, value) in [
        ("hello", "200 hello"),
        ("fetch", "refused"),
        ("eval", "refused"),
        ("here", "hae://app/"),
        ("end", r#"410 {"end":"stopped","detail":"last words"}"#),
        ("again", "200 hello"),
    ] {
        assert_eq!(out[key], value, "{key}: {out}");
    }
    for key in ["secure", "clipboard", "light"] {
        assert_eq!(out[key], true, "{key}: {out}");
    }
    assert_eq!(out["running"], 409, "{out}");
    assert_eq!(out["file"], 404, "{out}");
    assert_eq!(out["started"], 204, "{out}");
    // Loaded again, the page got an engine of its own, and the one before it ended first.
    assert!(log.contains(r#"{"last":"200 hello"}"#), "{log}");
    assert_eq!(log.matches("start").count(), 3 + 1, "{log}");
    assert_eq!(log.matches("\nend").count(), 3, "{log}");
    assert!(
        other.accept().is_err(),
        "something reached the other server"
    );
    let opened = std::fs::read_to_string(at("log.opened")).unwrap();
    assert_eq!(opened, format!("{address}/opened\n"));
}
