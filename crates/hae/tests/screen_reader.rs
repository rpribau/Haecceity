//! 0.3.2 TT2 (docs/design/V0.3.2-PART-B.md §10.2): `HAE_SCREEN_READER=1` through the real binary in a
//! pty: while a command runs, the terminal gets not one byte.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

/// Wait up to 30 s for `what` on the screen.
fn until(raw: &Arc<Mutex<Vec<u8>>>, what: &str) {
    let start = Instant::now();
    loop {
        let shown = screen_text(&raw.lock().unwrap(), (24, 80));
        if shown.contains(what) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "no {what:?} in {shown}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_while_a_command_runs() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    let project = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("c1", "bash", json!({"command": "sleep 5"}))]),
        answer("All quiet."),
    ])
    .await;
    let size = PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system().openpty(size).unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    cmd.args(["--permission-mode", "auto"]);
    cmd.cwd(&project.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", project.home.path());
    cmd.env("TERM", "xterm-256color");
    cmd.env("LANG", "en_US.UTF-8");
    cmd.env("HAE_SCREEN_READER", "1");
    cmd.env("HAE_CONFIG_CONTENT", config(&server, json!({})).to_string());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, project.home.path().join(dir));
    }
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let raw = Arc::new(Mutex::new(Vec::new()));
    let mut reader = pair.master.try_clone_reader().unwrap();
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let mut writer = pair.master.take_writer().unwrap();
    // as `tui_ready`: the start-up query is answered before a key
    while !(raw.lock().unwrap().windows(3)).any(|w| w == b"\x1b[c") {
        std::thread::sleep(Duration::from_millis(20));
    }
    writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    until(&raw, "Ready. Type a message");
    writer.write_all(b"go").unwrap();
    std::thread::sleep(Duration::from_millis(700));
    writer.write_all(b"\r").unwrap();
    until(&raw, "run sleep 5");
    std::thread::sleep(Duration::from_millis(1_000));
    let before = raw.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(2_500));
    let got = raw.lock().unwrap().clone();
    let quiet = String::from_utf8_lossy(&got[before..]).into_owned();
    until(&raw, "ran sleep 5: ok, 5 s");
    until(&raw, "Answer: All quiet.");
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(quiet, "", "written while nothing happened");
}
