//! T146 (security round SB12 of SIDEBAR.md): what `hae serve` says in its terminal when it starts,
//! in a folder of keys and on a port the agent's commands can reach. Each run has a temporary HOME of
//! its own and no model; the server is ended once it printed its pairing link.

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

/// T146-006 (SB11's lead 4): started in `~/.ssh`, the server says it serves "project .ssh", and then that
/// it does not open the folder.
#[tokio::test]
async fn t146_006_serve_in_a_folder_of_keys_names_no_such_project() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let keys = home.join(".ssh");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::write(keys.join("id_t146"), "FAKE-T146-KEY, not a key\n").unwrap();
    let said = banner(&home, &keys, false).await;
    assert!(said.contains("it holds keys"), "{said}");
    assert!(!said.contains("project .ssh"), "{said}");
}

/// T146-006 (SB11's lead 3): on a port the agent's commands can reach, the page shows this one place
/// alone (R27); the terminal says only that terminals are off.
#[tokio::test]
async fn t146_006_a_port_open_to_commands_says_that_one_place_is_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let project = home.join("code/tamarind");
    std::fs::create_dir_all(&project).unwrap();
    let said = banner(&home, &project, true).await;
    if !said.contains("is not one the agent's commands are kept from") {
        eprintln!("the isolation is not whole here, so the server is a parent: {said}");
        return;
    }
    assert!(said.contains("alone"), "{said}");
}
