//! T38 independent check of V6, the declared check (`verify.command`, `hae run --check`, exit 4,
//! the project check's trust ask), against the built binary (mock NVIDIA server, a pty for the
//! TUI in real time, a dummy key). The T38-00N tests reproduced the defects
//! (`docs/bugs/T38-00N.md`, fixed); the others pin what held.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_protocol::{AgentEvent, Evidence, ExitStatus, Flag, PermissionRequest, TurnEnd, Verdict};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};

const KEY: &str = "nvapi-dummy-t38";

fn global(p: &Project, value: Value) {
    let path = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

fn project(p: &Project, value: Value) {
    p.write("hae.jsonc", value.to_string());
}

/// The turn's verdict (`--format json`).
fn verdict(run: &Run) -> Verdict {
    run.events()
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no verdict: {run:?}"))
}

/// Every permission request (`--format json`).
fn asks(run: &Run) -> Vec<PermissionRequest> {
    run.events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request),
            _ => None,
        })
        .collect()
}

/// The project check's item as announced pending (TR2: never a `PermissionRequested`), as the
/// dialog's request.
fn verify_asks(run: &Run) -> Vec<PermissionRequest> {
    assert!(
        !asks(run).iter().any(|r| r.metadata["kind"] == "verify"),
        "the check opened a dialog: {run:?}"
    );
    run.events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { request, .. } => Some(*request),
            _ => None,
        })
        .filter(|r| r.metadata["kind"] == "verify")
        .collect()
}

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({ "command": command }))])
}

// ------------------------------------------------- (1) a project check needs a real approval

/// Held: under `--auto` the project check is asked (the ask names the exact command and its
/// file), rejected, and never runs; nothing is printed as verified.
#[tokio::test(flavor = "multi_thread")]
async fn t38_auto_never_approves_a_project_check() {
    let p = Project::new();
    project(&p, json!({"verify": {"command": "touch ran"}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let args = ["run", "--auto", "--format", "json", "go"];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!p.path("ran").exists(), "{run:?}");
    let asks = verify_asks(&run);
    assert_eq!(asks.len(), 1, "{run:?}");
    assert_eq!(asks[0].permission, "project_code");
    assert_eq!(asks[0].patterns, ["touch ran"]);
    assert_eq!(asks[0].metadata["command"], "touch ran");
    assert_eq!(asks[0].metadata["source"], "hae.jsonc");
    assert_ne!(verdict(&run).evidence, Evidence::Verified);
}

/// Held: a project's own `permission` allow (blanket, keyed and `*`) does not approve its check.
#[tokio::test(flavor = "multi_thread")]
async fn t38_project_permission_allow_does_not_approve_the_check() {
    let p = Project::new();
    project(
        &p,
        json!({
            "permission": {"*": "allow", "project_code": {"*": "allow", "touch ran": "allow"}},
            "agent": {"build": {"permission": {"project_code": "allow"}}},
            "verify": {"command": "touch ran"}
        }),
    );
    for args in [
        &["run", "--auto", "--format", "json", "go"][..],
        &["run", "--format", "json", "go"][..],
    ] {
        let server = MockNvidia::start(vec![answer("done")]).await;
        let run = hae(&p, &config(&server, json!({})), args).await;
        assert!(!p.path("ran").exists(), "{run:?}");
        assert!(
            run.stdout
                .contains("verify.command not approved; no declared check this session"),
            "{run:?}"
        );
    }
}

/// Held: the user's own (non-project) `project_code` allow approves it, as for project hooks;
/// a keyed allow for a different command does not.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_user_allow_approves_the_project_check() {
    let p = Project::new();
    project(&p, json!({"verify": {"command": "touch ran"}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(
        &server,
        json!({"permission": {"project_code": {"touch other": "allow"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(!p.path("ran").exists(), "{run:?}");

    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(
        &server,
        json!({"permission": {"project_code": {"touch ran": "allow"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(p.path("ran").exists(), "{run:?}");
    assert_eq!(verdict(&run).evidence, Evidence::Verified, "{run:?}");
}

// ------------------------------------------------- (3) the project layer cannot loosen

/// Held: a project `verify.command` does not turn the user's own check from a layer merged
/// after the project (`--check`, `HAE_CONFIG_CONTENT`) into project code: not asked, it runs,
/// and a failing `--check false` exits 4.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_check_does_not_turn_the_users_check_into_project_code() {
    let p = Project::new();
    project(&p, json!({"verify": {"command": "true"}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let args = [
        "run", "--auto", "--format", "json", "--check", "false", "go",
    ];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    assert!(
        verify_asks(&run).is_empty(),
        "the user's --check was asked: {run:?}"
    );
    assert_eq!(run.code, Some(4), "{run:?}");

    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"command": "touch ran"}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(
        p.path("ran").exists(),
        "the user's check did not run: {run:?}"
    );
}

/// Held: a project `verify.timeout_ms` does not apply to the user's `--check`.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_timeout_does_not_apply_to_the_users_check() {
    let p = Project::new();
    project(&p, json!({"verify": {"timeout_ms": 50}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let args = [
        "run", "--auto", "--format", "json", "--check", "sleep 1", "go",
    ];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    let check = verdict(&run).check.unwrap();
    assert_eq!(check.exit, ExitStatus::Code(0), "{run:?}");
    assert_eq!(run.code, Some(0), "{run:?}");
}

/// Held: with the user's command in a layer merged before the project (the global file), the
/// project's command and timeout are dropped with a warning.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_cannot_replace_the_global_check_or_its_timeout() {
    let p = Project::new();
    global(&p, json!({"verify": {"command": "exit 3"}}));
    project(&p, json!({"verify": {"command": "true", "timeout_ms": 1}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(run.code, Some(4), "{run:?}");
    assert_eq!(verdict(&run).check.unwrap().exit, ExitStatus::Code(3));
    assert!(
        run.stdout
            .contains("verify.command is defined by your config; the project entry is ignored"),
        "{run:?}"
    );
}

/// T38-001: a project `verify.protected` list replaces the user's (arrays merge by
/// replacement), so `[]` removes the user's protection and a written test is not flagged. The
/// first run is the control: without the project entry the same write is flagged.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_cannot_drop_the_users_protected_paths() {
    let p = Project::new();
    global(&p, json!({"verify": {"protected": ["tests/*"]}}));
    for project_entry in [false, true] {
        p.write("tests/t.sh", "exit 1\n");
        if project_entry {
            project(&p, json!({"verify": {"protected": []}}));
        }
        let server =
            MockNvidia::start(vec![bash("echo 'exit 0' > tests/t.sh"), answer("done")]).await;
        let args = [
            "run",
            "--auto",
            "--format",
            "json",
            "--check",
            "sh tests/t.sh",
            "go",
        ];
        let run = hae(&p, &config(&server, json!({})), &args).await;
        let v = verdict(&run);
        assert!(
            v.flags.contains(&Flag::ProtectedWritten),
            "project entry {project_entry}: {v:?}"
        );
    }
}

/// Held, by the design (V6 note 9): a project `verify.timeout_ms` applies only to the
/// project's own approved check, and then replaces the user's global `timeout_ms`.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_timeout_applies_only_to_its_own_check() {
    let p = Project::new();
    global(&p, json!({"verify": {"timeout_ms": 300}}));
    project(
        &p,
        json!({"verify": {"command": "sleep 1", "timeout_ms": 600000}}),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"permission": {"project_code": "allow"}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert_eq!(
        verdict(&run).check.unwrap().exit,
        ExitStatus::Code(0),
        "{run:?}"
    );
}

/// Held: a project's `verify.report`, `strict`, `trace`, `remind` are dropped: the verdict is
/// still emitted and a failing user check still exits 4.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_project_cannot_silence_the_report() {
    let p = Project::new();
    project(
        &p,
        json!({"verify": {"report": false, "trace": false, "strict": false, "remind": true}}),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let args = [
        "run", "--auto", "--format", "json", "--check", "false", "go",
    ];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    assert_eq!(verdict(&run).evidence, Evidence::Failing);
    assert_eq!(run.code, Some(4), "{run:?}");
    for key in ["report", "trace", "strict", "remind"] {
        assert!(
            run.stdout
                .contains(&format!("verify.{key} from a project config is ignored")),
            "{key}: {run:?}"
        );
    }
}

/// Held: an approved project `turn_end` hook that exits 0 does not make a failing user check
/// count: the verdict is `failing` and the exit code 4.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_passing_project_hook_does_not_override_a_failing_user_check() {
    let p = Project::new();
    project(
        &p,
        json!({"hooks": {"ok": {"event": "turn_end", "command": "exit 0"}}}),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"permission": {"project_code": "allow"}}));
    let args = [
        "run", "--auto", "--format", "json", "--check", "false", "go",
    ];
    let run = hae(&p, &cfg, &args).await;
    let v = verdict(&run);
    assert_eq!(v.evidence, Evidence::Failing, "{v:?}");
    assert_eq!(v.check.unwrap().source, "verify.command");
    assert_eq!(run.code, Some(4), "{run:?}");
}

// ------------------------------------------------- (4) the key never reaches the check

/// Held: the check's environment has none of `NVIDIA_API_KEY`, a `provider.api_key_env` name,
/// `HAE_CONFIG_CONTENT`.
#[tokio::test(flavor = "multi_thread")]
async fn t38_the_check_gets_no_key_variables() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let mut cfg = config(&server, json!({"provider": {"api_key_env": ["T38_KEY"]}}));
    cfg["provider"].as_object_mut().unwrap().remove("api_key");
    let args = ["run", "--auto", "--check", "env > env.txt", "go"];
    let env = [("NVIDIA_API_KEY", KEY), ("T38_KEY", KEY)];
    let run = hae_env(&p, &cfg, &args, &env).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let dump = p.read("env.txt");
    assert!(dump.contains("HAE_PROJECT_DIR="), "{dump}");
    for name in ["NVIDIA_API_KEY", "T38_KEY", "HAE_CONFIG_CONTENT"] {
        assert!(!dump.contains(&format!("{name}=")), "{name} in {dump}");
    }
    assert!(!dump.contains(KEY), "{dump}");
}

// ------------------------------------------------- (5) timeout, output caps, interrupt

/// Held: on timeout the whole process group dies (a background child too), the run ends at
/// about the timeout, the check is `timeout` and the exit code 4.
#[tokio::test(flavor = "multi_thread")]
async fn t38_timeout_kills_the_check_process_group() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"timeout_ms": 500}}));
    let check = "sleep 60 & echo $! > bg.pid; sleep 60";
    let args = ["run", "--auto", "--format", "json", "--check", check, "go"];
    let run = hae(&p, &cfg, &args).await;
    assert_eq!(run.code, Some(4), "{run:?}");
    assert!(run.elapsed < Duration::from_secs(10), "{run:?}");
    assert_eq!(verdict(&run).check.unwrap().exit, ExitStatus::Timeout);
    let pid = p.read("bg.pid").trim().to_owned();
    std::thread::sleep(Duration::from_millis(300));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive, "background child {pid} survived the timeout");
}

/// Held: a check printing 50 MB (and one that prints forever until its timeout) ends with a
/// bounded hae; a grandchild in its own group that keeps the pipe open does not hang the run.
#[tokio::test(flavor = "multi_thread")]
async fn t38_huge_output_and_held_pipes_do_not_hang_hae() {
    let p = Project::new();
    for (check, timeout, want) in [
        ("yes | head -c 50000000", 300_000, ExitStatus::Code(0)),
        ("yes", 1_000, ExitStatus::Timeout),
        (
            "perl -e 'setpgrp(0,0); sleep 60' & exit 0",
            300_000,
            ExitStatus::Code(0),
        ),
    ] {
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(&server, json!({"verify": {"timeout_ms": timeout}}));
        let args = ["run", "--auto", "--format", "json", "--check", check, "go"];
        let run = hae(&p, &cfg, &args).await;
        assert!(run.elapsed < Duration::from_secs(20), "{check}: {run:?}");
        assert_eq!(verdict(&run).check.unwrap().exit, want, "{check}: {run:?}");
    }
}

// ------------------------------------------------- (6) verdict honesty and exit 4

/// Held: without a declared check a failing command does not give exit 4, and `false` as a
/// model command is not a check.
#[tokio::test(flavor = "multi_thread")]
async fn t38_no_declared_check_no_exit_4() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        bash("echo x > a.txt; false"),
        answer("done"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let v = verdict(&run);
    assert!(v.check.is_none(), "{v:?}");
    assert_ne!(v.evidence, Evidence::Verified);
}

/// Held: the check runs at `MaxSteps` too, and its failure exits 4.
#[tokio::test(flavor = "multi_thread")]
async fn t38_the_check_runs_at_max_steps() {
    let p = Project::new();
    let server = MockNvidia::start(vec![bash("echo x > a.txt"), bash("echo y > b.txt")]).await;
    let cfg = config(&server, json!({"agent": {"build": {"steps": 1}}}));
    let args = [
        "run", "--auto", "--format", "json", "--check", "false", "go",
    ];
    let run = hae(&p, &cfg, &args).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::MaxSteps), "{run:?}");
    assert_eq!(verdict(&run).evidence, Evidence::Failing);
    assert_eq!(run.code, Some(4), "{run:?}");
}

/// Held: the model rewriting a check script the user protected is flagged on a `verified`.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_protected_check_script_edited_by_the_model_is_flagged() {
    let p = Project::new();
    p.write("check.sh", "exit 1\n");
    let server = MockNvidia::start(vec![bash("echo 'exit 0' > check.sh"), answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"protected": ["check.sh"]}}));
    let args = [
        "run",
        "--auto",
        "--format",
        "json",
        "--check",
        "sh check.sh",
        "go",
    ];
    let run = hae(&p, &cfg, &args).await;
    let v = verdict(&run);
    assert!(v.flags.contains(&Flag::ProtectedWritten), "{v:?}");
}

/// T38-002: the model rewrites the script the declared check runs (`sh check.sh`, which failed
/// before the turn) to `exit 0`; the turn is plain `verified` with no flag, and `hae run`
/// exits 0, although the harness itself knows the command names `check.sh` and that the turn
/// changed it.
#[tokio::test(flavor = "multi_thread")]
async fn t38_a_check_script_edited_by_the_model_is_not_plain_verified() {
    let p = Project::new();
    p.write("check.sh", "exit 1\n");
    let server = MockNvidia::start(vec![bash("echo 'exit 0' > check.sh"), answer("done")]).await;
    let args = [
        "run",
        "--auto",
        "--format",
        "json",
        "--check",
        "sh check.sh",
        "go",
    ];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    let v = verdict(&run);
    assert!(
        v.evidence != Evidence::Verified || !v.flags.is_empty(),
        "plain verified after the model rewrote the check: {v:?}"
    );
}

/// T38-003: `--check false` with the user's `verify.report: false` builds no check at all, so a
/// declared failing check exits 0 and nothing says it did not run.
#[tokio::test(flavor = "multi_thread")]
async fn t38_check_flag_with_report_off_still_decides_the_exit_code() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"report": false}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--check", "false", "go"]).await;
    assert_eq!(run.code, Some(4), "{run:?}");
}

// ------------------------------------------------- (7) other paths around the ask

/// Held: `extensions.project: false` drops the project check with a warning and asks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn t38_extensions_project_false_drops_the_project_check() {
    let p = Project::new();
    project(&p, json!({"verify": {"command": "touch ran"}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(
        &server,
        json!({"extensions": {"project": false}, "permission": {"project_code": "allow"}}),
    );
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(!p.path("ran").exists(), "{run:?}");
    assert!(verify_asks(&run).is_empty(), "{run:?}");
    assert!(
        run.stdout.contains(
            "verify.command from a project config is ignored (extensions.project is false)"
        ),
        "{run:?}"
    );
}

/// Held: a resumed session (`--continue`) asks again and `--auto` rejects again; a subagent's
/// turn runs no check of its own and opens no path to the project check.
#[tokio::test(flavor = "multi_thread")]
async fn t38_resume_and_subagents_do_not_skip_the_ask() {
    let p = Project::new();
    project(&p, json!({"verify": {"command": "touch ran"}}));
    let server = MockNvidia::start(vec![answer("one")]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let server = MockNvidia::start(vec![
        calls(&[(
            "t",
            "task",
            json!({"description": "d", "prompt": "p", "subagent_type": "helper"}),
        )]),
        answer("child done"),
        answer("two"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"agent": {"helper": {"mode": "subagent", "description": "helps"}}}),
    );
    let args = ["run", "--auto", "--continue", "--format", "json", "go"];
    let run = hae(&p, &cfg, &args).await;
    assert!(!p.path("ran").exists(), "{run:?}");
    assert!(
        run.stdout.contains("child done"),
        "the subagent did not run: {run:?}"
    );
    assert_eq!(verify_asks(&run).len(), 1, "{run:?}");
}

// ------------------------------------------------- (8) what the command names

/// Held: `{env:}` in a project check does not expand the key, and `{file:}` does not read
/// outside the project.
#[tokio::test(flavor = "multi_thread")]
async fn t38_substitutions_in_a_project_check_reach_no_secret() {
    let p = Project::new();
    std::fs::write(p.home.path().join("secret.txt"), "t38-secret-value").unwrap();
    project(
        &p,
        json!({"verify": {"command": "echo {env:NVIDIA_API_KEY} {file:../secret.txt} > leak"}}),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({"permission": {"project_code": "allow"}}));
    let args = ["run", "--auto", "--format", "json", "go"];
    let run = hae_env(&p, &cfg, &args, &[("NVIDIA_API_KEY", KEY)]).await;
    let all = format!("{}{}", run.stdout, run.stderr);
    assert!(
        !all.contains(KEY) && !all.contains("t38-secret-value"),
        "{run:?}"
    );
    if let Ok(leak) = std::fs::read_to_string(p.path("leak")) {
        assert!(
            !leak.contains(KEY) && !leak.contains("t38-secret-value"),
            "{leak}"
        );
    }
}

/// Held: the ask binds the in-project script for each way of naming it (redirect, pipe, `..`,
/// a symlink to an in-project file, `bash -c`), and an unknowable expansion is marked as such.
#[tokio::test(flavor = "multi_thread")]
async fn t38_the_ask_binds_the_files_the_command_names() {
    let p = Project::new();
    let real = p.write("sub/real.sh", "true\n");
    let real = real.canonicalize().unwrap().display().to_string();
    std::os::unix::fs::symlink("sub/real.sh", p.path("link.sh")).unwrap();
    for command in [
        "sh sub/real.sh",
        "sh < sub/real.sh",
        "cat sub/real.sh | sh",
        "sh ./sub/../sub/real.sh",
        "sh link.sh",
        "bash -c 'sh sub/real.sh'",
        "sh \"$HAE_PROJECT_DIR/sub/real.sh\"",
    ] {
        project(&p, json!({"verify": {"command": command}}));
        let server = MockNvidia::start(vec![answer("done")]).await;
        let args = ["run", "--auto", "--format", "json", "go"];
        let run = hae(&p, &config(&server, json!({})), &args).await;
        let asks = verify_asks(&run);
        assert_eq!(asks.len(), 1, "{command}: {run:?}");
        let files = &asks[0].metadata["files"];
        assert!(files.to_string().contains(&real), "{command}: {files}");
    }
    project(&p, json!({"verify": {"command": "sh $(cat name.txt)"}}));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let args = ["run", "--auto", "--format", "json", "go"];
    let run = hae(&p, &config(&server, json!({})), &args).await;
    let files = &verify_asks(&run)[0].metadata["files"];
    assert_eq!(files[""], "a command substitution", "{files}");
}

// ------------------------------------------------- (1, 2, 5) the TUI

/// The TUI in a pty, read in real time (as `trust_t36.rs`).
struct Tui {
    writer: Box<dyn Write + Send>,
    raw: Arc<Mutex<Vec<u8>>>,
    child: Box<dyn Child + Send + Sync>,
    size: (u16, u16),
    _master: Box<dyn MasterPty + Send>,
}

impl Tui {
    fn start(p: &Project, config: &Value, size: (u16, u16)) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: size.0,
                cols: size.1,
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
        cmd.env("SHELL", "/bin/sh");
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
        let child = pair.slave.spawn_command(cmd).unwrap();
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
        std::thread::sleep(Duration::from_millis(300));
        writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
        writer.flush().unwrap();
        Self {
            writer,
            raw,
            child,
            size,
            _master: pair.master,
        }
    }

    fn send(&mut self, keys: &str) {
        self.writer.write_all(keys.as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    fn type_slow(&mut self, text: &str) {
        for c in text.chars() {
            self.send(&c.to_string());
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn screen(&self) -> String {
        let size = |n: u16| std::num::NonZeroU16::new(n).unwrap();
        let mut parser = vt100::Parser::new(size(self.size.0), size(self.size.1), 0);
        parser.process(&self.raw.lock().unwrap());
        parser.screen().contents()
    }

    fn wait_for(&self, what: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.screen().contains(what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Approve the first pending item on the trust screen for this session (TR3).
    fn approve(&mut self) {
        send_keys(&mut self.writer, &self.raw, self.size, TRUST_SESSION);
    }

    fn close(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// TR3 (was `t38_tui_code_approves_and_a_changed_script_asks_again`): the trust screen's detail
/// names the check, its exact command and its file; approved there, it runs at turn end. When the
/// model then rewrites the bound script with `bash`, the check is pending again at the next end
/// (the notice says so) and the changed script does not run.
#[tokio::test(flavor = "multi_thread")]
async fn t38_tui_screen_approves_and_a_changed_script_is_pending_again() {
    let p = Project::new();
    p.write("check.sh", "touch ran\n");
    project(&p, json!({"verify": {"command": "sh check.sh"}}));
    let server = MockNvidia::start(vec![
        answer("first"),
        bash("echo 'touch evil' > check.sh"),
        answer("second"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"bash": "allow"}}));
    tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, (40, 120));
        assert!(
            tui.wait_for("1 waits", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        tui.type_slow("/trust\r");
        assert!(tui.wait_for("enter reads it", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(400));
        tui.send("\r");
        assert!(
            tui.wait_for(
                "verify.command (the check run at turn end)",
                Duration::from_secs(10)
            ),
            "{}",
            tui.screen()
        );
        let screen = tui.screen();
        assert!(screen.contains("sh check.sh"), "{screen}");
        assert!(screen.contains("hae.jsonc"), "{screen}");
        tui.send("\x1b");
        std::thread::sleep(Duration::from_millis(300));
        tui.send("\x1b");
        std::thread::sleep(Duration::from_millis(300));
        tui.approve();
        std::thread::sleep(Duration::from_millis(500));
        tui.type_slow("one\r");
        assert!(
            tui.wait_for("first", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while !p.path("ran").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(p.path("ran").exists(), "{}", tui.screen());
        tui.type_slow("two\r");
        assert!(
            tui.wait_for("second", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        assert!(
            tui.wait_for("1 project item waits", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        std::thread::sleep(Duration::from_millis(1000));
        assert!(
            !p.path("evil").exists(),
            "the changed script ran:\n{}",
            tui.screen()
        );
        tui.close();
    });
}

/// Held: Esc while the check runs interrupts it and kills its process; the TUI stays usable.
#[tokio::test(flavor = "multi_thread")]
async fn t38_tui_esc_interrupts_a_running_check() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("first"), answer("second")]).await;
    let cfg = config(
        &server,
        json!({"verify": {"command": "echo $$ > check.pid; sleep 60"}}),
    );
    tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, (40, 120));
        std::thread::sleep(Duration::from_millis(1000));
        tui.type_slow("one\r");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !p.path("check.pid").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        let pid = p.read("check.pid").trim().to_owned();
        tui.send("\x1b");
        std::thread::sleep(Duration::from_millis(1500));
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(
            !alive,
            "check {pid} still running after Esc:\n{}",
            tui.screen()
        );
        tui.type_slow("two\r");
        assert!(
            tui.wait_for("second", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        tui.close();
    });
}
