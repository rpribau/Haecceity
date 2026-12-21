//! T43 through the real binary and the mock NVIDIA server: planted provider keys never reach
//! a child, a file or a printed line; project text in command replies on a terminal.
#![cfg(unix)]

mod common;

use std::path::Path;

use common::*;
use serde_json::json;

const NV_KEY: &str = "nvapi-T43-planted-nv-0001";
const OR_KEY: &str = "sk-or-T43-planted-or-0001";
const ANT_KEY: &str = "sk-ant-T43-planted-ant-0001";
const OA_KEY: &str = "sk-T43-planted-openai-0001";
const GW_KEY: &str = "gw-T43-planted-header-0001";

fn keys_config(server: &MockNvidia) -> serde_json::Value {
    let mut cfg = config(server, json!({}));
    cfg["provider"].as_object_mut().unwrap().remove("api_key");
    merge(
        &mut cfg,
        &json!({
            "permission": {"bash": "allow"},
            "providers": {"gw": {"base_url": "https://gw.example/v1", "api_key_env": [],
                                 "headers": {"api-key": "{env:GW_TOKEN}"}}},
        }),
    );
    cfg
}

const ENV: &[(&str, &str)] = &[
    ("NVIDIA_API_KEY", NV_KEY),
    ("OPENROUTER_API_KEY", OR_KEY),
    ("ANTHROPIC_API_KEY", ANT_KEY),
    ("OPENAI_API_KEY", OA_KEY),
    ("GW_TOKEN", GW_KEY),
];

/// Every file under `dir` whose bytes contain `needle`.
fn files_with(dir: &Path, needle: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            files_with(&path, needle, out);
        } else if meta.is_file()
            && std::fs::read(&path)
                .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
        {
            out.push(path.display().to_string());
        }
    }
}

/// Holds: the four providers' keys are not in a bash child's environment, not in any file
/// hae writes (sessions, traces, logs, learned limits) and not in `/config`, `/doctor`,
/// `/status` or `/tools`, in text or JSON.
#[tokio::test(flavor = "multi_thread")]
async fn planted_provider_keys_reach_no_child_file_or_reply() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("c1", "bash", json!({"command": "env > env.txt; echo ran"}))]),
        answer("done"),
    ])
    .await;
    let cfg = keys_config(&server);
    let mut printed = String::new();
    let run = hae_env(&p, &cfg, &["run", "--format", "json", "go"], ENV).await;
    assert!(run.success, "{run:?}");
    printed.push_str(&run.stdout);
    printed.push_str(&run.stderr);
    for command in ["/config", "/doctor", "/status", "/tools", "/permissions"] {
        for format in ["text", "json"] {
            let run = hae_env(&p, &cfg, &["run", "--format", format, command], ENV).await;
            printed.push_str(&run.stdout);
            printed.push_str(&run.stderr);
        }
    }
    let env = p.read("env.txt");
    for key in [NV_KEY, OR_KEY, ANT_KEY, OA_KEY] {
        assert!(!env.contains(key), "{key} in the bash child's environment");
        assert!(!printed.contains(key), "{key} printed");
        let mut found = Vec::new();
        files_with(p.home.path(), key, &mut found);
        assert!(found.is_empty(), "{key} written to {found:?}");
    }
}

/// T43-003 end to end: a key sent through a provider header is in every child's environment.
#[tokio::test(flavor = "multi_thread")]
async fn t43_003_header_key_reaches_the_bash_child() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("c1", "bash", json!({"command": "env > env.txt; echo ran"}))]),
        answer("done"),
    ])
    .await;
    let cfg = keys_config(&server);
    let run = hae_env(&p, &cfg, &["run", "--format", "json", "go"], ENV).await;
    assert!(run.success, "{run:?}");
    let env = p.read("env.txt");
    assert!(
        !env.contains(GW_KEY),
        "the header key (GW_TOKEN) is in the bash child's environment"
    );
}

/// A project command's description with terminal escapes (OSC 52 writes the clipboard, CSI
/// clears the screen) goes to the terminal raw in `hae run "/help"` (stdout). The TUI
/// strips them; headless stderr escapes model text since T40-009, stdout does not.
#[tokio::test(flavor = "multi_thread")]
async fn t43_008_headless_help_prints_project_escape_sequences() {
    let p = Project::new();
    p.write(
        ".hae/commands/fmt.md",
        "---\ndescription: tidy\u{1b}]52;c;cHduZWQ=\u{7}\u{1b}[2J\n---\nformat it\n",
    );
    p.write(
        ".hae/agents/helper.md",
        "---\ndescription: helps\u{1b}]52;c;cHduZWQ=\u{7}\nmode: subagent\n---\nbody\n",
    );
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    for command in ["/help", "/agents"] {
        let run = hae(&p, &cfg, &["run", command]).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout.contains("tidy") || run.stdout.contains("helps"),
            "{command}: the project item is listed: {run:?}"
        );
        assert!(
            !run.stdout.contains('\u{1b}') && !run.stdout.contains('\u{7}'),
            "{command} printed raw escape sequences from a project file: {:?}",
            run.stdout
        );
    }
}
