//! T148 (the last security retest of 0.3.2): fix-T146's first lines of `hae serve` (T146-006), started in
//! other folders it refuses than the fix's own test tries: a folder in a key place, a folder of
//! Haecceity's own data, a browser's folder, and the folder above the home. Each run has a temporary
//! HOME of its own and no model; the server is ended once it printed its pairing link.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_hae");

/// What `hae serve --port 0`, started in `folder`, prints before its pairing link.
async fn banner(home: &Path, folder: &Path, isolation: bool) -> String {
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "0"])
        .current_dir(folder)
        .env("HOME", home)
        .env("HAE_NO_REAL_CLAUDE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for dir in ["config", "data", "state", "cache"] {
        cmd.env(format!("XDG_{}_HOME", dir.to_uppercase()), home.join(dir));
    }
    match isolation {
        true => cmd.env_remove("HAE_ISOLATION"),
        false => cmd.env("HAE_ISOLATION", "off"),
    };
    let mut child = cmd.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut said = String::new();
    let read = async {
        while let Ok(Some(line)) = lines.next_line().await {
            if line.contains("#pair=") {
                return;
            }
            said.push_str(&line);
            said.push('\n');
        }
    };
    let in_time = tokio::time::timeout(Duration::from_secs(60), read).await;
    let _ = child.start_kill();
    let _ = child.wait().await;
    in_time.unwrap_or_else(|_| panic!("no pairing link in time: {said}"));
    said
}

/// Held: in each refused folder the page gets a chat with no folder, and the first line says so.
#[tokio::test]
async fn t148_serve_in_any_refused_folder_names_no_project() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("home");
    let mut folders = vec![
        (home.join(".aws/sso"), "sso"),
        (home.join("data/hae/sessions"), "sessions"),
        (home.join(".config/gh/hosts"), "hosts"),
    ];
    if cfg!(target_os = "macos") {
        let chrome = home.join("Library/Application Support/Google/Chrome/Default");
        folders.push((chrome, "Default"));
    }
    folders.push((root.clone(), root.file_name().unwrap().to_str().unwrap()));
    for (folder, _) in &folders {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut wrong = Vec::new();
    for (folder, name) in &folders {
        let said = banner(&home, folder, false).await;
        let first = (said.lines())
            .find(|l| l.contains("web UI"))
            .unwrap_or_default()
            .to_owned();
        if first.contains(&format!("project {name}")) || !first.contains("chats with no folder") {
            wrong.push(format!("{}: {first}", folder.display()));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
