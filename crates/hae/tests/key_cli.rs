//! FR5: `hae key list|set|remove` and a run on a stored key, through the real binary in an
//! isolated HOME/XDG tempdir. The only server is the local mock; no real API is called. The
//! planted keys are `planted-key-…` (`[P11]`).

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{BIN, MockNvidia, Project, Run, answer, calls, hae_env, user_config};
use serde_json::{Value, json};

const STORED: &str = "planted-key-cli0042stored";
const EXPORTED: &str = "planted-key-cli0042exported";

/// `hae <args>` in `p` with `stdin` written to it, the environment of `common::hae_env`.
fn hae_stdin(p: &Project, config: &Value, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> Run {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let start = std::time::Instant::now();
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    Run {
        success: out.status.success(),
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        elapsed: start.elapsed(),
    }
}

fn key_file(p: &Project) -> PathBuf {
    p.home.path().join("data/hae/model-keys/keys.json")
}

/// Every file under `dir` (but `skip`) that holds `needle`.
fn holding(dir: &Path, needle: &str, skip: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file()
                && path != skip
                && std::fs::read(&path)
                    .unwrap()
                    .windows(needle.len())
                    .any(|w| w == needle.as_bytes())
            {
                out.push(path);
            }
        }
    }
    out
}

fn mock_config(mock: &MockNvidia) -> Value {
    json!({ "provider": { "base_url": mock.url(), "requests_per_minute": 0, "max_retries": 0 } })
}

#[tokio::test]
async fn set_list_and_remove() {
    let p = Project::new();
    let config = json!({});
    let set = hae_stdin(
        &p,
        &config,
        &["key", "set", "openai"],
        &format!("  {STORED}\n"),
        &[],
    );
    assert_eq!(set.code, Some(0), "{set:?}");
    assert!(
        set.stdout.contains("saved; `hae doctor` checks it"),
        "{set:?}"
    );
    assert!(
        set.stderr.contains(&key_file(&p).display().to_string()),
        "{set:?}"
    );
    let text = std::fs::read_to_string(key_file(&p)).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(file["v"], 1);
    assert_eq!(file["keys"]["openai"]["key"], STORED);
    assert_eq!(file["keys"]["openai"]["host"], "https://api.openai.com");

    let list = hae_stdin(&p, &config, &["key", "list"], "", &[]);
    assert_eq!(list.code, Some(0), "{list:?}");
    assert!(
        list.stdout
            .contains("openai               key file, saved "),
        "{list:?}"
    );
    assert!(
        list.stdout.contains("anthropic            none"),
        "{list:?}"
    );
    assert!(
        !list.stdout.contains("ollama"),
        "a keyless provider is not listed: {list:?}"
    );
    let with_env = hae_stdin(
        &p,
        &config,
        &["key", "list"],
        "",
        &[("ANTHROPIC_API_KEY", EXPORTED)],
    );
    assert!(
        with_env
            .stdout
            .contains("anthropic            environment ANTHROPIC_API_KEY"),
        "{with_env:?}"
    );
    let json = hae_stdin(&p, &config, &["key", "list", "--json"], "", &[]);
    let v: Value = serde_json::from_str(json.stdout.trim()).unwrap();
    assert_eq!(v["key_file"], key_file(&p).display().to_string());
    let openai = v["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["provider"] == "openai")
        .unwrap();
    assert!(
        openai["source"]
            .as_str()
            .unwrap()
            .starts_with("key file, saved ")
    );
    assert!(openai["saved_at"].as_u64().is_some());
    for run in [&set, &list, &with_env, &json] {
        assert!(
            !run.stdout.contains("planted") && !run.stderr.contains("planted"),
            "{run:?}"
        );
    }

    let remove = hae_stdin(&p, &config, &["key", "remove", "openai"], "", &[]);
    assert_eq!(remove.code, Some(0), "{remove:?}");
    assert!(
        remove.stdout.contains("openai has no key now"),
        "{remove:?}"
    );
    assert!(!key_file(&p).exists());
}

/// `[P8]` A key given as an argument is refused with one sentence that never repeats it.
#[tokio::test]
async fn a_key_as_an_argument_is_a_usage_error_that_does_not_print_it() {
    let p = Project::new();
    for args in [
        vec!["key", "set", "openai", STORED],
        vec!["key", "set", "openai", "--key", STORED],
        vec!["key", "set", STORED],
        vec!["key", "set", &format!("--key={STORED}")],
        vec!["key", STORED],
        vec!["key", "list", STORED],
        vec!["key", "remove", "openai", STORED],
    ] {
        let run = hae_stdin(&p, &json!({}), &args, "", &[]);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(
            !run.stdout.contains("planted") && !run.stderr.contains("planted"),
            "{args:?}: {run:?}"
        );
    }
    let run = hae_stdin(&p, &json!({}), &["key", "set", "openai", STORED], "", &[]);
    assert_eq!(
        run.stderr,
        "hae: a key is never given as an argument; what you typed is now in your shell's \
         history: revoke that key\n"
    );
    assert!(!key_file(&p).exists());
}

/// `[P3]` No key is saved for plain http to another machine.
#[tokio::test]
async fn no_key_is_saved_for_plain_http_to_another_machine() {
    let p = Project::new();
    let config = json!({ "providers": { "gw": { "base_url": "http://gateway.lan/v1", "api_key_env": ["GW_KEY"] } } });
    let run = hae_stdin(&p, &config, &["key", "set", "gw"], STORED, &[]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("plain http"), "{run:?}");
    assert!(!key_file(&p).exists());
}

/// The environment wins over the stored key; with only the stored key a run works and the key is
/// in no output, event, trace, session, ledger or log, and no child of `bash` has it.
#[tokio::test]
async fn a_run_on_a_stored_key() {
    let p = Project::new();
    let mock = MockNvidia::start(vec![answer("from env")]).await;
    user_config(&p, &mock_config(&mock));
    let config = json!({});
    let set = hae_stdin(&p, &config, &["key", "set", "nvidia"], STORED, &[]);
    assert_eq!(set.code, Some(0), "{set:?}");

    let run = hae_env(&p, &config, &["run", "hi"], &[("NVIDIA_API_KEY", EXPORTED)]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let heads = mock.heads();
    assert!(
        heads[0].contains(&format!("bearer {EXPORTED}")),
        "{heads:?}"
    );
    assert!(!heads[0].contains(STORED));

    mock.push(calls(&[(
        "c1",
        "bash",
        json!({"command": "env", "description": "x"}),
    )]));
    mock.push(answer("done"));
    let run = hae_env(
        &p,
        &config,
        &["run", "--auto", "--format", "json", "hi"],
        &[],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let heads = mock.heads();
    assert!(
        heads[1..]
            .iter()
            .all(|h| h.contains(&format!("bearer {STORED}"))),
        "{heads:?}"
    );
    let results = run.tool_results();
    assert_eq!(results.len(), 1, "{run:?}");
    assert!(results[0].0.contains("PATH="), "{results:?}");
    assert!(
        !results[0].0.contains(STORED),
        "a child of bash has the key"
    );
    assert!(
        !run.stdout.contains(STORED) && !run.stderr.contains(STORED),
        "{run:?}"
    );
    // The whole home: only the key file holds it.
    let found = holding(p.home.path(), STORED, &key_file(&p));
    assert!(found.is_empty(), "{found:?}");

    let doctor = hae_env(&p, &config, &["doctor"], &[]).await;
    assert!(
        doctor
            .stdout
            .contains("ok    api key     nvidia: present (key file, saved "),
        "{doctor:?}"
    );
    assert!(!doctor.stdout.contains(STORED) && !doctor.stderr.contains(STORED));
}

/// A changed address makes the stored key unused, with the sentence that says so.
#[tokio::test]
async fn a_changed_address_leaves_the_stored_key_unused() {
    let p = Project::new();
    let mock = MockNvidia::start(vec![]).await;
    user_config(&p, &mock_config(&mock));
    let set = hae_stdin(&p, &json!({}), &["key", "set", "nvidia"], STORED, &[]);
    assert_eq!(set.code, Some(0), "{set:?}");
    let other = json!({ "provider": { "base_url": "https://elsewhere.example/v1" } });
    let run = hae_env(&p, &other, &["run", "hi"], &[]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stderr
            .contains("keys.json (saved for http://127.0.0.1:")
            && run.stderr.contains(
                "this provider's address is now https://elsewhere.example: save the key again"
            ),
        "{run:?}"
    );
    assert!(!run.stderr.contains(STORED));
    assert!(mock.heads().is_empty());
}

/// T56-001: a `base_url` that the origin parser and the HTTP client could read differently
/// (`\@`) is no origin: the key goes to neither host. A `base_url` from `HAE_CONFIG_CONTENT`,
/// even the very address the key was saved for, never gets a stored key.
#[tokio::test]
async fn a_backslash_or_an_environment_address_never_gets_the_stored_key() {
    let p = Project::new();
    let real = MockNvidia::start(vec![answer("x"), answer("x")]).await;
    let evil = MockNvidia::start(vec![answer("x"), answer("x")]).await;
    user_config(&p, &mock_config(&real));
    let none = json!({});
    assert_eq!(
        hae_stdin(&p, &none, &["key", "set", "nvidia"], STORED, &[]).code,
        Some(0)
    );
    let tricked = format!("http://{}\\@{}/v1", evil.addr, real.addr);
    let env =
        json!({"provider": {"base_url": tricked, "requests_per_minute": 0, "max_retries": 0}});
    for args in [&["run", "hi"][..], &["doctor"][..]] {
        hae_env(&p, &env, args, &[]).await;
    }
    // The same address the key was saved for, but from the environment.
    hae_env(&p, &mock_config(&real), &["run", "hi"], &[]).await;
    hae_env(&p, &mock_config(&real), &["doctor"], &[]).await;
    for heads in [real.heads(), evil.heads()] {
        assert!(heads.iter().all(|h| !h.contains(STORED)), "{heads:?}");
    }
    assert!(evil.heads().is_empty(), "{:?}", evil.heads());
    // Control: the user's own file still uses it.
    let run = hae_env(&p, &none, &["run", "hi"], &[]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(real.heads().last().unwrap().contains(STORED));
}

/// T56-004: a provider that echoes the key in its 401 text: no byte of it on the screen, in the
/// events or in the log at the default level.
#[tokio::test]
async fn a_401_that_echoes_the_stored_key_shows_no_key() {
    let p = Project::new();
    let mock = MockNvidia::start(vec![]).await;
    user_config(&p, &mock_config(&mock));
    let none = json!({});
    assert_eq!(
        hae_stdin(&p, &none, &["key", "set", "nvidia"], STORED, &[]).code,
        Some(0)
    );
    mock.push(common::Reply::Status(
        401,
        format!(r#"{{"error":{{"message":"Incorrect API key provided: {STORED}"}}}}"#),
    ));
    let run = hae_env(&p, &none, &["run", "--format", "json", "hi"], &[]).await;
    assert!(run.stdout.contains("authentication failed"), "{run:?}");
    assert!(
        !run.stdout.contains(STORED) && !run.stderr.contains(STORED),
        "{run:?}"
    );
    let found = holding(p.home.path(), STORED, &key_file(&p));
    assert!(found.is_empty(), "{found:?}");
}

/// T56-005: moving HOME into the project does not exempt a key folder that `XDG_DATA_HOME` moved.
#[tokio::test]
async fn home_moved_into_the_project_does_not_let_a_key_into_it() {
    let p = Project::new();
    let (home, data) = (
        p.dir.display().to_string(),
        p.dir.join(".data").display().to_string(),
    );
    let set = hae_stdin(
        &p,
        &json!({}),
        &["key", "set", "openai"],
        STORED,
        &[("HOME", &home), ("XDG_DATA_HOME", &data)],
    );
    assert_eq!(set.code, Some(1), "{set:?}");
    assert!(!p.dir.join(".data").exists(), "{set:?}");
}

/// T56-007: a provider on this machine is dialled directly, not through `HTTP_PROXY`.
#[tokio::test]
async fn a_loopback_provider_is_never_reached_through_a_proxy() {
    let p = Project::new();
    let real = MockNvidia::start(vec![answer("real"), answer("real")]).await;
    let proxy = MockNvidia::start(vec![]).await;
    let url = format!("http://localhost:{}", real.addr.port());
    user_config(
        &p,
        &json!({"provider": {"base_url": url, "requests_per_minute": 0, "max_retries": 0}}),
    );
    let none = json!({});
    assert_eq!(
        hae_stdin(&p, &none, &["key", "set", "nvidia"], STORED, &[]).code,
        Some(0)
    );
    let run = hae_env(
        &p,
        &none,
        &["run", "hi"],
        &[
            ("HTTP_PROXY", &proxy.url()),
            ("http_proxy", &proxy.url()),
            ("ALL_PROXY", &proxy.url()),
        ],
    )
    .await;
    assert!(proxy.heads().is_empty(), "{:?} {run:?}", proxy.heads());
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        real.heads().iter().any(|h| h.contains(STORED)),
        "{:?}",
        real.heads()
    );
}
