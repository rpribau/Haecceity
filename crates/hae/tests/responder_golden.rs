//! UI5: `hae run`'s answers to every ask kind it can meet, in every headless mode, recorded
//! from the binary before the headless policy moved to `hae_core::responder` and compared
//! byte for byte after (stdout, stderr, exit code; only the temporary home, session ids and macOS's
//! `/private/etc` are normalised). `HAE_UPDATE_GOLDEN=1` rewrites `tests/golden/responder/`.

mod common;

use std::path::PathBuf;

use common::*;
use serde_json::{Value, json};

/// The headless modes: `(name, arguments before the prompt)`.
const MODES: &[(&str, &[&str])] = &[
    ("default", &["run"]),
    ("auto", &["run", "--auto"]),
    ("manual", &["run", "--permission-mode", "manual"]),
    (
        "manual_auto",
        &["run", "--permission-mode", "manual", "--auto"],
    ),
    (
        "accept_edits",
        &["run", "--permission-mode", "accept-edits"],
    ),
    ("plan", &["run", "--permission-mode", "plan"]),
    ("plan_auto", &["run", "--permission-mode", "plan", "--auto"]),
    ("questions", &["run", "--questions"]),
    ("questions_auto", &["run", "--questions", "--auto"]),
];

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/responder")
}

/// `text` with the temporary home and session ids replaced.
fn normalise(text: &str, p: &Project) -> String {
    let home = p.home.path();
    let mut out = text.to_owned();
    for spelling in [
        home.canonicalize().unwrap().display().to_string(),
        home.display().to_string(),
    ] {
        out = out.replace(&spelling, "<HOME>");
    }
    // SB1: the isolation's start line is printed where the mode is not full (Linux, until SB2)
    // and not on macOS; `tests/isolation.rs` proves it. The golden files are the same on both.
    let out: String = out
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("isolation: "))
        .collect();
    // macOS resolves /etc to /private/etc; the golden files are the same on Linux.
    let out = out.replace("/private/etc/", "/etc/");
    // A message that names a path and, after it, the path it resolves to (macOS: /var -> /private/var)
    // names it once on Linux, where the two are the same: one spelling on both.
    let out = out
        .split('\n')
        .map(|line| {
            let mut words: Vec<&str> = Vec::new();
            for w in line.split(' ') {
                if !(w.starts_with("<HOME>") && words.last() == Some(&w)) {
                    words.push(w);
                }
            }
            words.join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut result = String::new();
    let mut rest = out.as_str();
    while let Some(i) = rest.find("ses_") {
        result.push_str(&rest[..i]);
        let tail = &rest[i + 4..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        result.push_str("ses_<ID>");
        rest = &tail[end..];
    }
    result.push_str(rest);
    result
}

/// Runs `scenario` in every mode and compares with (or writes) its golden file.
async fn check(scenario: &str, setup: impl Fn(&Project), script: impl Fn(&Project) -> Vec<Reply>) {
    let mut record = String::new();
    for (mode, args) in MODES {
        let p = Project::new();
        setup(&p);
        let mut replies = script(&p);
        replies.extend([answer("done"), answer("done")]);
        let server = MockNvidia::start(replies).await;
        let mut argv: Vec<&str> = args.to_vec();
        argv.push("go");
        let run = hae(&p, &config(&server, json!({})), &argv).await;
        record.push_str(&format!(
            "=== {mode}: hae {}\nexit: {:?}\n--- stdout\n{}\n--- stderr\n{}\n",
            argv.join(" "),
            run.code,
            normalise(&run.stdout, &p),
            normalise(&run.stderr, &p),
        ));
    }
    let path = golden_dir().join(format!("{scenario}.txt"));
    if std::env::var_os("HAE_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden_dir()).unwrap();
        std::fs::write(&path, &record).unwrap();
        return;
    }
    let golden = std::fs::read_to_string(&path).unwrap_or_default();
    if golden != record {
        let first = golden
            .lines()
            .zip(record.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        panic!(
            "{scenario}: the headless answers changed (first differing line {}):\n--- golden\n{}\n--- now\n{}",
            first + 1,
            golden
                .lines()
                .skip(first)
                .take(8)
                .collect::<Vec<_>>()
                .join("\n"),
            record
                .lines()
                .skip(first)
                .take(8)
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}

fn one(id: &str, tool: &str, args: Value) -> Vec<Reply> {
    vec![calls(&[(id, tool, args)])]
}

fn nothing(_: &Project) {}

#[tokio::test(flavor = "multi_thread")]
async fn bash_plain() {
    check("bash_plain", nothing, |_| {
        one(
            "b",
            "bash",
            json!({"command": "echo hi", "description": "say hi"}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bash_interpreter_input_is_a_forced_ask() {
    check("bash_interpreter", nothing, |_| {
        one(
            "b",
            "bash",
            json!({"command": "python3 - <<'EOF'\nprint(1)\nEOF", "description": "py"}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn webfetch() {
    check("webfetch", nothing, |_| {
        one(
            "w",
            "webfetch",
            json!({"url": "http://127.0.0.1:9/nothing"}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn external_directory_read() {
    check("external_read", nothing, |_| {
        one("r", "read", json!({"filePath": "/etc/hosts"}))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn config_file_edit() {
    check("config_edit", nothing, |p| {
        one(
            "w",
            "write",
            json!({"filePath": p.path("hae.json"), "content": "{}"}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn env_file_read() {
    check(
        "env_read",
        |p| {
            p.write(".env", "TOKEN=planted-value\n");
        },
        |p| one("r", "read", json!({"filePath": p.path(".env")})),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn trust_store_edit() {
    check("trust_store_edit", nothing, |p| {
        let file = p.home.path().join("state/hae/trust/evil.json");
        one("w", "write", json!({"filePath": file, "content": "{}"}))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_folder_edit() {
    check("memory_edit", nothing, |p| {
        let file = p.home.path().join("data/hae/memory/MEMORY.md");
        one(
            "w",
            "write",
            json!({"filePath": file, "content": "remember"}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doom_loop_feedback() {
    check("doom_feedback", nothing, |p| {
        let missing = json!({"filePath": p.path("missing.txt")});
        (1..=3)
            .map(|i| calls(&[(&format!("r{i}"), "read", missing.clone())]))
            .collect()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn doom_loop_stop() {
    check("doom_stop", nothing, |p| {
        let missing = json!({"filePath": p.path("missing.txt")});
        (1..=8)
            .map(|i| calls(&[(&format!("r{i}"), "read", missing.clone())]))
            .collect()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exit_plan() {
    check("exit_plan", nothing, |_| {
        one("e", "exit_plan", json!({"plan": "1. do it"}))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_user() {
    check("ask_user", nothing, |_| {
        one(
            "q",
            "ask_user",
            json!({"question": "Which colour?", "options": ["blue", "red"]}),
        )
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn session_search_all_projects() {
    check(
        "session_search_all",
        |p| {
            // another project's saved session, so the tool is offered
            let dir = p.sessions_dir();
            std::fs::create_dir_all(&dir).unwrap();
            let session = json!({
                "format_version": 2, "id": "ses_other", "title": "old", "agent": "build",
                "provider": "nvidia", "model": "m", "thinking": false, "project": "/elsewhere",
                "messages": [{"role": "user", "content": "the zebracorn plan"}],
                "summary_index": null, "todos": [],
                "last_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
                "total_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
                "created_at": 1, "updated_at": 1
            });
            std::fs::write(dir.join("ses_other.json"), session.to_string()).unwrap();
        },
        |_| {
            one(
                "s",
                "session_search",
                json!({"query": "zebracorn", "all_projects": true}),
            )
        },
    )
    .await;
}
