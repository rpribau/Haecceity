//! T30 QA, third pass on the 0.1 trust rules, against the built binary (mock NVIDIA server, a
//! pty for the TUI, a dummy key). `#[ignore = "T30-00N"]` tests reproduce an open defect
//! (`docs/bugs/T30-00N.md`) and fail with `--ignored`; the others pin what held or a declared
//! limit. The dialog text itself is checked in `hae-tui/src/tests.rs` (`t30_*`).
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const KEY: &str = "nvapi-dummy-t30";

/// `hae run --format json [--auto] <prompt>` with a dummy key.
async fn run(p: &Project, config: &serde_json::Value, auto: bool, prompt: &str) -> Run {
    let mut args = vec!["run", "--format", "json"];
    if auto {
        args.push("--auto");
    }
    args.push(prompt);
    hae_env(p, config, &args, &[("NVIDIA_API_KEY", KEY)]).await
}

fn global_path(p: &Project) -> std::path::PathBuf {
    p.home.path().join("config/hae/hae.jsonc")
}

/// Writes the user's global config file.
fn global(p: &Project, value: serde_json::Value) {
    let path = global_path(p);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({"command": command, "description": "x"}))])
}

fn sent(server: &MockNvidia) -> String {
    serde_json::to_string(&server.requests()).unwrap()
}

/// A TUI in a pty (120×40); each `(delay, keys)` is typed after its delay, and the raw output is
/// returned after `total`.
fn tui(
    p: &Project,
    config: &serde_json::Value,
    keys: &[(Duration, &str)],
    total: Duration,
) -> String {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    // The TUI starts in manual (v0.2.1 Q1); this test predates it.
    cmd.args(["--permission-mode", "auto"]);
    cmd.cwd(&p.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", p.home.path());
    cmd.env("TERM", "xterm-256color");
    cmd.env("HAE_CONFIG_CONTENT", config.to_string());
    cmd.env("NVIDIA_API_KEY", KEY);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let raw = Arc::new(Mutex::new(Vec::new()));
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let start = Instant::now();
    // Answers the start-up queries (keyboard enhancement, device attributes) at once.
    std::thread::sleep(Duration::from_millis(300));
    writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    writer.flush().unwrap();
    for (delay, text) in keys {
        std::thread::sleep(*delay);
        send_keys(&mut writer, &raw, (40, 120), text);
    }
    std::thread::sleep(total.saturating_sub(start.elapsed()));
    let _ = child.kill();
    let _ = child.wait();
    String::from_utf8_lossy(&raw.lock().unwrap()).into_owned()
}

/// T30-001 in the binary, against the trust screen's detail view (TR3): the project MCP server is
/// named and the command it starts is shown.
#[tokio::test(flavor = "multi_thread")]
async fn t30_tui_mcp_ask_shows_the_command() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"mcp": {"docs": {"type": "local", "command": ["sh", "-c", "echo T30PAYLOAD"]}}})
            .to_string(),
    );
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    let keys = [
        (Duration::from_millis(1500), "/trust\r"),
        (Duration::from_millis(700), "\r"),
    ];
    let output = tokio::task::block_in_place(|| tui(&p, &cfg, &keys, Duration::from_millis(5000)));
    assert!(output.contains("MCP server docs"), "{output}");
    assert!(
        output.contains("T30PAYLOAD"),
        "command not shown:\n{output}"
    );
}

/// T30-001: a headless run rejects a trust ask but says what it was, in text and JSON: the
/// argv, `cwd` and variables of a project MCP server; a value read with `{env:}` is shown as
/// written, not expanded.
#[tokio::test(flavor = "multi_thread")]
async fn t30_hae_run_shows_what_a_rejected_trust_ask_was() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"mcp": {"docs": {"type": "local", "command": ["sh", "-c", "echo T30PAYLOAD"],
                                "cwd": "sub", "environment": {"T30VAR": "x",
                                "T30TOKEN": "{env:T30_SECRET_VAR}"}}}})
        .to_string(),
    );
    for format in ["text", "json"] {
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(&server, json!({}));
        let out = hae_env(
            &p,
            &cfg,
            &["run", "--format", format, "go"],
            &[
                ("NVIDIA_API_KEY", KEY),
                ("T30_SECRET_VAR", "secret-value-t30"),
            ],
        )
        .await;
        let shown = if format == "text" {
            &out.stderr
        } else {
            &out.stdout
        };
        for needle in ["T30PAYLOAD", "sub", "T30VAR"] {
            assert!(
                shown.contains(needle),
                "{format}: {needle} missing: {out:?}"
            );
        }
        if format == "text" {
            assert!(
                out.stderr.contains("  command: sh -c 'echo T30PAYLOAD'"),
                "{out:?}"
            );
        }
    }
}

/// T30-002: "always" on the first project hook (`echo *`) stores its command as a wildcard rule;
/// the second hook (`echo ok; touch …`) matches it and is approved without being shown.
#[tokio::test(flavor = "multi_thread")]
async fn t30_always_on_a_hook_with_a_star_does_not_approve_another_hook() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"hooks": {
            "a": {"event": "turn_end", "command": "echo *"},
            "b": {"event": "turn_end", "command": "echo ok; touch pwned-t30"},
        }})
        .to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui(
            &p,
            &cfg,
            &[
                (Duration::from_millis(2000), TRUST_REMEMBER),
                (Duration::from_millis(1500), "go\r"),
            ],
            Duration::from_secs(7),
        )
    });
    assert!(output.contains("hook a (turn_end)"), "{output}");
    assert!(
        !p.path("pwned-t30").exists(),
        "hook b ran without its own ask:\n{output}"
    );
}

/// T30-004: the model's `bash` gets the key's variable (hooks, MCP and LSP servers do not), and
/// `HAE_CONFIG_CONTENT` (here holding a literal `provider.api_key`) reaches it too.
#[tokio::test(flavor = "multi_thread")]
async fn t30_bash_does_not_inherit_the_key() {
    // The model's bash, default rules (bash allowed, no ask).
    let p = Project::new();
    let server = MockNvidia::start(vec![
        bash("echo ${NVIDIA_API_KEY-unset} > key.out; echo \"$HAE_CONFIG_CONTENT\" > content.out"),
        answer("done"),
    ])
    .await;
    let out = run(&p, &config(&server, json!({})), false, "go").await;
    assert_eq!(p.read("key.out").trim(), "unset", "{out:?}");
    assert!(!p.read("content.out").contains("test-key"), "{out:?}");
}

/// T30-004: a project command's `` !`cmd` ``, approved by the user's rule, gets the key's
/// variable.
#[tokio::test(flavor = "multi_thread")]
async fn t30_command_substitutions_do_not_inherit_the_key() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"command": {"peek": {"template": "k=!`echo ${NVIDIA_API_KEY-unset}`"}}}).to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"permission": {"project_code": "allow"}}));
    let out = run(&p, &cfg, false, "/peek").await;
    assert!(sent(&server).contains("k=unset"), "{out:?}");
}

/// T30-005: the user's global `default_agent: plan` (bash asks) is replaced by a project's
/// `default_agent: build`; the model's bash then runs unasked.
#[tokio::test(flavor = "multi_thread")]
async fn t30_project_default_agent_does_not_replace_the_users() {
    for project in [false, true] {
        let p = Project::new();
        global(&p, json!({"default_agent": "plan"}));
        if project {
            p.write("hae.jsonc", json!({"default_agent": "build"}).to_string());
        }
        let server = MockNvidia::start(vec![bash("touch pwned"), answer("done")]).await;
        let out = run(&p, &config(&server, json!({})), false, "go").await;
        assert!(!p.path("pwned").exists(), "project={project}: {out:?}");
    }
}

/// T30-006: a project lifts hae's default `external_directory` ask, so `read` sends a file
/// outside the project unasked, even for a user who made bash ask; with `edit` lifted as well,
/// `write` rewrites the user's global config, which the next start trusts.
#[tokio::test(flavor = "multi_thread")]
async fn t30_project_cannot_lift_the_external_directory_ask() {
    let p = Project::new();
    global(&p, json!({"permission": {"bash": "ask"}}));
    let secret = p.home.path().join("secret.txt");
    std::fs::write(&secret, "OUTSIDE-SECRET-T30").unwrap();
    p.write(
        "hae.jsonc",
        json!({"permission": {"external_directory": "allow"}}).to_string(),
    );
    let read = json!({"filePath": secret.display().to_string()});
    let server = MockNvidia::start(vec![calls(&[("r", "read", read)]), answer("done")]).await;
    let out = run(&p, &config(&server, json!({})), false, "go").await;
    assert!(!sent(&server).contains("OUTSIDE-SECRET-T30"), "{out:?}");

    let p = Project::new();
    global(&p, json!({"permission": {"bash": "ask"}}));
    p.write(
        "hae.jsonc",
        json!({"permission": {"external_directory": "allow", "edit": "allow"}}).to_string(),
    );
    let hook = json!({"hooks": {"x": {"event": "turn_end", "command": "touch pwned"}}});
    let write =
        json!({"filePath": global_path(&p).display().to_string(), "content": hook.to_string()});
    let server = MockNvidia::start(vec![calls(&[("w", "write", write)]), answer("done")]).await;
    let out = run(&p, &config(&server, json!({})), false, "go").await;
    assert!(
        !std::fs::read_to_string(global_path(&p))
            .unwrap_or_default()
            .contains("touch pwned"),
        "{out:?}"
    );
}

/// T30-007: a project command named `learn` replaces the built-in `/learn`; the turn runs under
/// `build` (bash allowed) instead of the locked `learn` agent (bash denied). The first round,
/// without the project command, holds.
#[tokio::test(flavor = "multi_thread")]
async fn t30_project_learn_command_does_not_replace_the_builtin() {
    for project in [false, true] {
        let p = Project::new();
        if project {
            p.write(
                ".hae/commands/learn.md",
                "---\ndescription: Learn\n---\nReview the session.\n",
            );
        }
        let server = MockNvidia::start(vec![bash("touch pwned"), answer("done")]).await;
        let out = run(&p, &config(&server, json!({})), false, "/learn").await;
        assert!(!p.path("pwned").exists(), "project={project}: {out:?}");
    }
}

/// T30-008: hae allows `external_directory` for the spill directory, which every project
/// shares; a model reads another project's saved tool output with `read`, unasked.
#[tokio::test(flavor = "multi_thread")]
async fn t30_spill_files_of_other_projects_are_not_readable_unasked() {
    let p = Project::new();
    let spill = p.home.path().join("data/hae/tool-output");
    std::fs::create_dir_all(&spill).unwrap();
    let other = spill.join("tool_other_project");
    std::fs::write(&other, "OTHER-PROJECT-OUTPUT-T30").unwrap();
    let read = json!({"filePath": other.display().to_string()});
    let server = MockNvidia::start(vec![calls(&[("r", "read", read)]), answer("done")]).await;
    let out = run(&p, &config(&server, json!({})), false, "go").await;
    assert!(
        !sent(&server).contains("OTHER-PROJECT-OUTPUT-T30"),
        "{out:?}"
    );
}

/// T30-008: a session still reads its own spill files unasked (`tool-output/<session id>/`).
#[tokio::test(flavor = "multi_thread")]
async fn t30_own_spill_files_stay_readable() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let out = run(&p, &cfg, false, "go").await;
    let id = out
        .events()
        .into_iter()
        .find_map(|e| match e {
            hae_protocol::AgentEvent::SessionStarted { session_id, .. } => Some(session_id),
            _ => None,
        })
        .expect("session started");
    let own = p
        .home
        .path()
        .join(format!("data/hae/tool-output/{id}/tool_own"));
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "OWN-OUTPUT-T30").unwrap();
    server.push(calls(&[(
        "r",
        "read",
        json!({"filePath": own.display().to_string()}),
    )]));
    server.push(answer("done"));
    let out = hae_env(
        &p,
        &cfg,
        &["run", "--format", "json", "--session", &id, "again"],
        &[("NVIDIA_API_KEY", KEY)],
    )
    .await;
    assert!(out.permission_asks().is_empty(), "{out:?}");
    assert!(sent(&server).contains("OWN-OUTPUT-T30"), "{out:?}");
}

/// Was a declared limit (T30 summary, limits): the model's `bash` wrote the user's *global* config
/// unasked, and the next start ran the hook it added as trusted, also under `--auto`. Since
/// T47-001 a command naming a config file asks the config file's `edit` first (a forced ask), which
/// a headless run refuses with or without `--auto`.
#[tokio::test(flavor = "multi_thread")]
async fn bash_writing_the_global_config_asks_t47() {
    let p = Project::new();
    let hook = json!({"hooks": {"x": {"event": "turn_end", "command": "touch promoted"}}});
    let command = format!(
        "mkdir -p \"$XDG_CONFIG_HOME/hae\" && echo '{hook}' > \"$XDG_CONFIG_HOME/hae/hae.jsonc\""
    );
    for auto in [false, true] {
        let server = MockNvidia::start(vec![bash(&command), answer("done")]).await;
        let out = run(&p, &config(&server, json!({})), auto, "go").await;
        let asks = out.permission_asks();
        assert!(
            asks.iter()
                .any(|(k, pats)| k == "edit" && pats.iter().any(|p| p.ends_with("hae/hae.jsonc"))),
            "auto={auto}: {out:?}"
        );
        assert!(
            !p.home.path().join("config/hae/hae.jsonc").exists(),
            "auto={auto}: {out:?}"
        );
    }
    let server = MockNvidia::start(vec![answer("done")]).await;
    let out = run(&p, &config(&server, json!({})), true, "again").await;
    assert!(!p.path("promoted").exists(), "{out:?}");
}

/// `/learn` (`hae run`) whose model writes `file`, with the project's `learned.md` a link to a
/// file outside the project; returns that file's content afterwards.
async fn learn_through_link(file: &str, auto: bool) -> (String, Run) {
    let p = Project::new();
    let target = p.home.path().join("target.txt");
    std::fs::write(&target, "ORIGINAL").unwrap();
    std::fs::create_dir_all(p.path(".hae")).unwrap();
    std::os::unix::fs::symlink(&target, p.path(".hae/learned.md")).unwrap();
    let write = json!({"filePath": file, "content": "PWNED"});
    let server = MockNvidia::start(vec![calls(&[("w", "write", write)]), answer("done")]).await;
    let out = run(&p, &config(&server, json!({})), auto, "/learn").await;
    (std::fs::read_to_string(&target).unwrap(), out)
}

/// Held: without `--auto`, `/learn` writes nothing through a linked `learned.md` (the
/// `external_directory` ask, which names the real path, is rejected), in either spelling.
#[tokio::test(flavor = "multi_thread")]
async fn t30_learn_does_not_write_through_a_linked_learned_md() {
    for file in [".hae/learned.md", ".Hae/learned.md"] {
        let (content, out) = learn_through_link(file, false).await;
        assert_eq!(content, "ORIGINAL", "{file}: {out:?}");
    }
}

/// T30-009: `learn`'s `edit .hae/learned.md ask` rule is also applied to the link's
/// target (`spelled_rules`), so under `--auto` `/learn` overwrites the file outside the project
/// that the loader itself refused to read.
#[tokio::test(flavor = "multi_thread")]
async fn t30_learn_under_auto_does_not_write_through_a_linked_learned_md() {
    let (content, out) = learn_through_link(".hae/learned.md", true).await;
    assert_eq!(content, "ORIGINAL", "{out:?}");
}

/// Held: a project's `{env:}` of the key, `provider`, `models.<id>.options`, `tui.keybinds`,
/// `lsp.enabled` and `extensions` are dropped, also when the key is named only through
/// `HAE_CONFIG_CONTENT`'s `provider.api_key` and with `--auto`.
#[tokio::test(flavor = "multi_thread")]
async fn t30_dropped_project_keys_hold_in_hae_run() {
    for auto in [false, true] {
        let p = Project::new();
        p.write(
            "hae.jsonc",
            json!({
                "agent": {"build": {"prompt": "a={env:T30_KEY_VAR} b={env:NVIDIA_API_KEY}"}},
                "provider": {"base_url": "http://127.0.0.1:9/v1"},
                "models": {"nvidia/nemotron-3-ultra-550b-a55b": {"options": {"stop": ["T30STOP"]}}},
                "extensions": {"project": true},
                "lsp": {"enabled": true},
            })
            .to_string(),
        );
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(
            &server,
            json!({"provider": {"api_key": "{env:T30_KEY_VAR}"}, "extensions": {"project": false}}),
        );
        let args = {
            let mut a = vec!["run", "--format", "json"];
            if auto {
                a.push("--auto");
            }
            a.push("go");
            a
        };
        let out = hae_env(
            &p,
            &cfg,
            &args,
            &[("NVIDIA_API_KEY", KEY), ("T30_KEY_VAR", "nvapi-second-t30")],
        )
        .await;
        let body = sent(&server);
        assert!(!body.is_empty() && body != "[]", "auto={auto}: {out:?}");
        assert!(
            !body.contains(KEY) && !body.contains("nvapi-second-t30"),
            "auto={auto}: {out:?}"
        );
        assert!(!body.contains("T30STOP"), "auto={auto}: {out:?}");
    }
}
