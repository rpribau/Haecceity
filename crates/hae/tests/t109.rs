//! T109: the last test round's faults before the stable 0.3.1, against the built binary (mock
//! NVIDIA server, a temporary home, made-up secrets).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

/// The files under `dir` that hold `word`.
fn holding(dir: &std::path::Path, word: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(holding(&path, word));
        } else if String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(word) {
            out.push(path);
        }
    }
    out
}

/// T109-001: no output of `hae run`, in either format, and nothing it writes holds a secret of a
/// project's MCP servers; the program, the host and the option names are there.
#[tokio::test(flavor = "multi_thread")]
async fn t109_001_a_run_shows_no_secret_of_a_pending_server() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"mcp": {
            "far": {"type": "remote", "url": "https://mcp.example/sse?token=madeupA&page=2",
                "headers": {"Authorization": "Bearer madeupB"}},
            "near": {"type": "local", "command": ["srv-made-up", "--token", "madeupC", "--api-key=madeupD",
                "-H", "Authorization: Bearer madeupE", "--port", "8123"],
                "environment": {"SOME_API_KEY": "madeupF"}},
        }})
        .to_string(),
    );
    for args in [
        &["run", "go"][..],
        &["run", "--format", "json", "go"],
        &["mcp", "list"],
        &["mcp", "list", "--json"],
        &["mcp", "get", "near"],
        &["mcp", "get", "far", "--json"],
        &["config", "show"],
        &["trust", "list"],
        &["doctor"],
    ] {
        let server = MockNvidia::start(vec![answer("done")]).await;
        let run = hae(&p, &config(&server, json!({})), args).await;
        let out = format!("{}{}", run.stdout, run.stderr);
        assert!(!out.contains("madeup"), "{args:?}: {run:?}");
        if args[0] == "run" {
            for kept in [
                "srv-made-up",
                "--token",
                "--api-key=***",
                "Authorization: Bearer ***",
                "8123",
                "SOME_API_KEY",
                "https://mcp.example/sse?token=***&page=2",
            ] {
                assert!(out.contains(kept), "{args:?}: {kept}: {run:?}");
            }
        }
    }
    // The project's own file is the only one: no session, trace, state or log.
    let written = holding(p.home.path(), "madeup");
    assert!(
        written.iter().all(|f| f.ends_with("project/hae.jsonc")),
        "{written:?}"
    );
}

/// T109-001: what `hae mcp add` stores in clear with `--literal` it does not print, nor does the
/// refusal of an entry or a file it cannot read.
#[tokio::test(flavor = "multi_thread")]
async fn t109_001_mcp_add_and_errors_print_no_secret() {
    let p = Project::new();
    let none = json!({});
    let add = |args: &[&str]| -> Vec<String> {
        (["mcp", "add"].iter().chain(args))
            .map(|a| (*a).to_owned())
            .collect()
    };
    for (args, code) in [
        (
            add(&[
                "l",
                "--literal",
                "--env",
                "SOME_API_KEY=madeupA",
                "--",
                "srv-made-up",
                "--token",
                "madeupB",
                "-H",
                "Authorization: Bearer madeupC",
            ]),
            0,
        ),
        (
            add(&[
                "m",
                "--literal",
                "--",
                "srv-made-up",
                "-H",
                "Authorization: Bearer madeupD",
            ]),
            0,
        ),
        // T85-005: a program's header with a token is refused without `--literal`.
        (
            add(&[
                "n",
                "--",
                "srv-made-up",
                "-H",
                "Authorization: Bearer madeupI",
            ]),
            1,
        ),
        (
            add(&[
                "r",
                "--literal",
                "https://madeupE@mcp.example/sse?key=madeupF",
            ]),
            0,
        ),
        (
            add(&[
                "b",
                "https://mcp.example/sse",
                "--header",
                "Authorization: Bearer madeupG",
            ]),
            1,
        ),
        (
            add(&["f", "ftp://madeupH@mcp.example/sse", "--header", "A=b"]),
            1,
        ),
    ] {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let run = hae(&p, &none, &args).await;
        assert_eq!(run.code, Some(code), "{args:?}: {run:?}");
        let out = format!("{}{}", run.stdout, run.stderr);
        assert!(!out.contains("madeup"), "{args:?}: {run:?}");
    }
    let stored = std::fs::read_to_string(p.home.path().join("config/hae/mcp.json")).unwrap();
    assert!(stored.contains("madeupB"), "stored as given: {stored}");
    for name in ["l", "m", "r"] {
        let run = hae(&p, &none, &["mcp", "get", name]).await;
        assert!(!run.stdout.contains("madeup"), "{run:?}");
    }

    // Your own servers wait for your approval too, and a run says so in both formats.
    for format in ["text", "json"] {
        let server = MockNvidia::start(vec![answer("done")]).await;
        let args = ["run", "--format", format, "go"];
        let run = hae(&p, &config(&server, json!({})), &args).await;
        let out = format!("{}{}", run.stdout, run.stderr);
        assert!(!out.contains("madeup"), "{run:?}");
        let events: &[&str] = match format {
            "json" => &["trust_pending", "trust_state", "srv-made-up", "mcp.example"],
            _ => &["[trust] pending mcp l", "srv-made-up", "mcp.example"],
        };
        for shown in events {
            assert!(out.contains(shown), "{shown}: {run:?}");
        }
    }

    // A command written as one string is a type error, which quotes it.
    let p = Project::new();
    user_config(
        &p,
        &json!({"mcp": {"l": {"type": "local", "command": "srv-made-up --token madeupI"}}}),
    );
    let run = hae(&p, &none, &["mcp", "list"]).await;
    let out = format!("{}{}", run.stdout, run.stderr);
    assert!(out.contains("srv-made-up --token ***"), "{run:?}");
    assert!(!out.contains("madeupI"), "{run:?}");
}
