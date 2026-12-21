//! CM4: `/config`, `/doctor`, `/memory` and `/trace` through the real binary. The secret-leak
//! tests plant a key and `{env:}` values in every place the loader keeps them (the key, a
//! provider header, credentials and a query in the base URL, MCP env, headers, URL and
//! arguments, LSP env, a loader warning that echoes a value) and check that no reply, in text
//! or JSON, carries any of them.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::AgentEvent;
use serde_json::{Value, json};

/// Every planted value contains this marker; no output may.
const MARK: &str = "PLANTED";

const ENV: &[(&str, &str)] = &[
    ("NVIDIA_API_KEY", "nvapi-PLANTED-process-key-0001"),
    ("CM4_KEY", "nvapi-PLANTED-env-key-0002"),
    ("CM4_HEADER", "hdr-PLANTED-value-0003"),
    ("CM4_MCP_ENV", "ghp_PLANTED-mcp-env-0004"),
    ("CM4_BEARER", "tok-PLANTED-bearer-0005"),
    ("CM4_LSP_ENV", "lsp-PLANTED-env-0006"),
    // PV1: one key per built-in provider that reads one, and a configured provider's key
    ("OPENROUTER_API_KEY", "sk-or-PLANTED-openrouter-0009"),
    ("OPENAI_API_KEY", "sk-PLANTED-openai-0010"),
    ("ANTHROPIC_API_KEY", "sk-ant-PLANTED-anthropic-0011"),
    ("CM4_ACME_KEY", "acme-PLANTED-literal-0012"),
    ("CM4_ACME_HEADER", "acme-PLANTED-header-0013"),
];

fn leaky_config() -> Value {
    json!({
        "provider": {
            "base_url": "https://user:pw-PLANTED-url@nim.example:8443/v1?key=q-PLANTED-query",
            "api_key": "{env:CM4_KEY}",
            "headers": { "X-Token": "{env:CM4_HEADER}" },
            "requests_per_minute": 0,
            "max_retries": 0,
        },
        "mcp": {
            "gh": {
                "type": "local",
                "command": ["srv", "--token", "arg-PLANTED-token"],
                "environment": { "GH_TOKEN": "{env:CM4_MCP_ENV}" },
                "enabled": false,
            },
            "web": {
                "type": "remote",
                "url": "https://a:b-PLANTED@mcp.example/PLANTED-path-token/x?t=PLANTED-q2",
                "headers": { "Authorization": "Bearer {env:CM4_BEARER}" },
                "enabled": false,
            },
        },
        "lsp": { "servers": { "zz": {
            "command": ["zz-lsp-not-installed"],
            "extensions": [".zz"],
            "env": { "TOKEN": "{env:CM4_LSP_ENV}" },
        } } },
        "providers": {
            "acme": {
                "base_url": "https://u:p-PLANTED@acme.example/v1?k=PLANTED-q3",
                "api_key": "{env:CM4_ACME_KEY}",
                "headers": { "X-Acme": "{env:CM4_ACME_HEADER}" },
            },
        },
        // an agent on another provider: `/doctor` checks that provider's key too
        "agent": { "scout": { "mode": "subagent", "model": "openrouter/vendor/m" } },
        // a loader warning about this value names the reference (T43-001)
        "tui": { "permission_mode": "{env:CM4_KEY}" },
    })
}

fn reply(run: &Run) -> (String, bool, Value) {
    run.events()
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::CommandReply {
                text,
                is_error,
                data,
                ..
            } => Some((text, is_error, data)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no command_reply: {run:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn config_and_doctor_never_print_a_key_or_an_env_value() {
    let p = Project::new();
    let cfg = leaky_config();
    for command in ["/config", "/doctor"] {
        let run = hae_env(&p, &cfg, &["run", "--format", "json", command], ENV).await;
        assert_eq!(run.code, Some(0), "{command} {run:?}");
        let (text, error, data) = reply(&run);
        assert!(!error, "{text}");
        assert!(!text.contains(MARK), "{command} leaked:\n{text}");
        assert!(!data.to_string().contains(MARK), "{command} leaked: {data}");
        // the reply line on stdout as a whole (escaped or not)
        let line = run
            .stdout
            .lines()
            .find(|l| l.contains("command_reply"))
            .unwrap();
        assert!(!line.contains(MARK), "{line}");
        let run = hae_env(&p, &cfg, &["run", command], ENV).await;
        assert!(
            !run.stdout.contains(MARK),
            "{command} leaked:\n{}",
            run.stdout
        );
    }
    let run = hae_env(&p, &cfg, &["run", "--format", "json", "/config"], ENV).await;
    let (text, _, _) = reply(&run);
    for want in [
        "provider     https://nim.example:8443/v1, key set (provider.api_key), headers X-Token",
        "mcp          gh: local srv, env GH_TOKEN, disabled",
        "mcp          web: remote https://mcp.example, headers Authorization, disabled",
        "  HAE_CONFIG_CONTENT",
        "  - tui.permission_mode: unknown mode {env:CM4_KEY}; ignored",
        "provider     acme: https://acme.example, key set (providers.acme.api_key)",
        "provider     anthropic: https://api.anthropic.com, key set (ANTHROPIC_API_KEY)",
        "provider     ollama: http://localhost:11434, key not needed",
        "provider     openai: https://api.openai.com, key set (OPENAI_API_KEY)",
        "provider     openrouter: https://openrouter.ai, key set (OPENROUTER_API_KEY)",
        "provider     custom: base URL not set, key not needed",
        "scout: openrouter vendor/m",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    let run = hae_env(&p, &cfg, &["run", "--format", "json", "/doctor"], ENV).await;
    let (text, _, data) = reply(&run);
    assert!(
        text.contains("ok    api key        present (provider.api_key)"),
        "{text}"
    );
    assert!(
        text.contains("ok    api key openrouter present (OPENROUTER_API_KEY)"),
        "{text}"
    );
    assert!(
        !text.contains("api key openai"),
        "only providers in use: {text}"
    );
    assert!(data["checks"].as_array().is_some_and(|c| !c.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_reports_the_key_present_or_absent_and_works_offline() {
    let p = Project::new();
    // No `api_key`: the key comes from the variable, then from the env file, or not at all.
    let base = json!({"provider": {
        "base_url": "http://127.0.0.1:9/v1",
        "api_key_env": ["CM4_DOCTOR_KEY"],
        "requests_per_minute": 0,
    }});
    let key = [("CM4_DOCTOR_KEY", "nvapi-PLANTED-doctor-0007")];
    let run = hae_env(&p, &base, &["run", "/doctor"], &key).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout
            .contains("ok    api key        present (CM4_DOCTOR_KEY)"),
        "{run:?}"
    );
    assert!(!run.stdout.contains(MARK), "{}", run.stdout);
    // From a dotenv file (the value is read to answer, never shown).
    p.write("keys.env", "CM4_DOCTOR_KEY=nvapi-PLANTED-file-0008\n");
    let mut file = base.clone();
    file["provider"]["env_file"] = json!("keys.env");
    let run = hae_env(&p, &file, &["run", "/doctor"], &[]).await;
    assert!(
        run.stdout
            .contains("ok    api key        present (keys.env)"),
        "{run:?}"
    );
    assert!(!run.stdout.contains(MARK), "{}", run.stdout);
    // Without a key, `hae run` itself refuses before any command (the doctor runs in the
    // TUI then); the unit test `doctor::tests` covers the `fail` line.
    let run = hae_env(&p, &base, &["run", "/doctor"], &[]).await;
    assert_ne!(run.code, Some(0), "{run:?}");
    assert!(!run.stderr.contains(MARK) && !run.stdout.contains(MARK));
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_lists_instruction_files_and_sizes() {
    let p = Project::new();
    p.write("AGENTS.md", "0123456789");
    p.write(".hae/learned.md", "use make test\n");
    let server = MockNvidia::start(vec![answer("never")]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--format", "json", "/memory"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let (text, error, data) = reply(&run);
    assert!(!error);
    assert!(text.contains("       10 bytes  "), "{text}");
    assert!(text.contains("/AGENTS.md\n"), "{text}");
    assert!(text.contains("       14 bytes  "), "{text}");
    assert!(
        text.contains(".hae/learned.md is capped at 4096 bytes"),
        "{text}"
    );
    assert_eq!(data["files"].as_array().map(Vec::len), Some(2), "{data}");
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn trace_without_a_turn_says_so() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("never")]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "/trace"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.starts_with("no verdict yet"), "{run:?}");
    assert!(server.requests().is_empty());
}
