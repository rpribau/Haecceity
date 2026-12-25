//! PV1 end to end (docs/research/providers.md §4.2-4.9): two providers on two mock servers,
//! the main model on `nvidia` and a subagent on `openrouter`. Each key reaches only its own
//! base URL, and no provider's key is in a child process's environment.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::TurnEnd;
use serde_json::json;

fn completed(run: &Run) {
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.success, "{run:?}");
}

const NV_KEY: &str = "nvapi-dummy-pv1";
const OR_KEY: &str = "sk-or-dummy-pv1";

#[tokio::test(flavor = "multi_thread")]
async fn each_key_reaches_only_its_provider() {
    let p = Project::new();
    let main = MockNvidia::start(vec![
        calls(&[(
            "t1",
            "task",
            json!({"description": "Check env", "subagent_type": "review", "prompt": "Check in this project."}),
        )]),
        answer("Finished."),
    ])
    .await;
    let other = MockNvidia::start(vec![
        calls(&[("c1", "bash", json!({"command": "env > env.txt"}))]),
        answer("checked"),
    ])
    .await;
    let mut cfg = config(&main, json!({}));
    // The keys come from the environment, not from the config.
    cfg["provider"].as_object_mut().unwrap().remove("api_key");
    merge(
        &mut cfg,
        &json!({
            "providers": {"openrouter": {"base_url": other.url()}},
            "agent": {"review": {"mode": "subagent", "description": "Reviews.",
                                 "model": "openrouter/acme/coder-1"}},
            "permission": {"bash": "allow"},
        }),
    );
    let run = hae_env(
        &p,
        &cfg,
        &["run", "--auto", "--format", "json", "go"],
        &[("NVIDIA_API_KEY", NV_KEY), ("OPENROUTER_API_KEY", OR_KEY)],
    )
    .await;
    completed(&run);
    assert_eq!(run.text(), "Finished.");

    // Chat requests only: discovery may also ask the servers (PV2).
    let chat = |heads: Vec<String>| -> Vec<String> {
        heads
            .into_iter()
            .filter(|h| h.starts_with("post /chat/completions"))
            .collect()
    };
    let (main_heads, other_heads) = (chat(main.heads()), chat(other.heads()));
    assert_eq!(main_heads.len(), 2, "{main_heads:?}");
    assert_eq!(other_heads.len(), 2, "{other_heads:?}");
    for head in &main_heads {
        assert!(
            head.contains(&format!("authorization: bearer {NV_KEY}")),
            "{head}"
        );
        assert!(!head.contains(OR_KEY), "{head}");
    }
    for head in &other_heads {
        assert!(
            head.contains(&format!("authorization: bearer {OR_KEY}")),
            "{head}"
        );
        assert!(!head.contains(NV_KEY), "{head}");
    }
    assert_eq!(
        main.requests()[0]["model"],
        "nvidia/nemotron-3-ultra-550b-a55b"
    );
    assert_eq!(other.requests()[0]["model"], "acme/coder-1");

    let env = std::fs::read_to_string(p.path("env.txt")).unwrap();
    for name in ["NVIDIA_API_KEY", "OPENROUTER_API_KEY"] {
        assert!(
            !env.contains(name),
            "{name} in the bash child's environment"
        );
    }
    for secret in [NV_KEY, OR_KEY] {
        assert!(!env.contains(secret));
        assert!(!run.stdout.contains(secret), "{secret} in the event stream");
    }
}

/// A provider that needs no key (`ollama`) sends no `Authorization` header; a provider whose
/// key is missing fails at startup with the variable's name.
#[tokio::test(flavor = "multi_thread")]
async fn keyless_provider_and_missing_key() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("local")]).await;
    let mut cfg = config(&server, json!({}));
    merge(
        &mut cfg,
        &json!({"model": "ollama/qwen3:8b", "providers": {"ollama": {"base_url": server.url()}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert_eq!(server.requests()[0]["model"], "qwen3:8b");
    assert!(
        server.heads().iter().all(|h| !h.contains("authorization")),
        "{:?}",
        server.heads()
    );

    let mut cfg = config(&server, json!({}));
    merge(&mut cfg, &json!({"model": "openai/gpt-5"}));
    let run = hae(&p, &cfg, &["run", "go"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("OPENAI_API_KEY"), "{run:?}");
}
