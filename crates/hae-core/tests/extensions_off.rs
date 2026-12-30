//! With no extension configured the first request must stay byte-identical to the one before
//! the v0.1 extensions (design `docs/design/V0.1-EXTENSIONS.md`, F2): every later package
//! leaves this snapshot unchanged.

mod common;

use common::{Harness, ScriptedProvider, text};
use hae_config::LoadOptions;
use hae_core::{EngineDeps, SessionStore};
use hae_tools::ToolRegistry;
use serde_json::json;

const CHILD: &str = "HAE_EXTENSIONS_OFF_CHILD";

/// Re-runs itself with `XDG_CONFIG_HOME` on an empty directory, so the global config dir (G)
/// is empty without touching the host's (`set_var` is unsafe, and unsafe code is forbidden).
#[test]
fn request_with_no_extensions_is_pinned() {
    if std::env::var_os(CHILD).is_some() {
        return tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(first_request());
    }
    let home = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "request_with_no_extensions_is_pinned",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "the pinned request changed (see the output above)"
    );
}

async fn first_request() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    let config = hae_config::load(&LoadOptions {
        cwd: project.clone(),
        global_dir: hae_config::config_dir(),
        ..LoadOptions::default()
    })
    .unwrap();
    let provider = ScriptedProvider::new(vec![text("done")]);
    // WE9: the web engine as the host builds it from this config (nothing is fetched).
    let web = std::sync::Arc::new(
        hae_core::web::build(&config, &dir.path().join("data"), None, None).unwrap(),
    );
    let deps = EngineDeps {
        config,
        provider: provider.clone(),
        tools: ToolRegistry::with_builtins(),
        start_mcp: true,
        store: SessionStore {
            dir: dir.path().join("sessions"),
        },
        resume: None,
        cwd: project.clone(),
        spill_dir: dir.path().join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: None,
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: Some(web),
        knowledge: None,
        team: None,
    };
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("hi").await;

    let request = h.provider.requests().remove(0);
    let mut messages = serde_json::to_string(&request.messages)
        .unwrap()
        .replace(&project.display().to_string(), "[project]")
        .replace(
            &format!("Platform: {}", std::env::consts::OS),
            "Platform: [platform]",
        );
    let date = messages.find("Today's date: ").unwrap() + "Today's date: ".len();
    messages.replace_range(date..date + "YYYY-MM-DD".len(), "[date]");
    let messages: serde_json::Value = serde_json::from_str(&messages).unwrap();
    let pinned = json!({
        "model": request.model,
        "messages": messages,
        "tools": request.tools,
        "tool_choice": format!("{:?}", request.tool_choice),
        "parallel_tool_calls": request.parallel_tool_calls,
        "temperature": request.temperature,
        "top_p": request.top_p,
        "top_k": request.top_k,
        "max_tokens": request.max_tokens,
        "enable_thinking": request.reasoning.on,
        "reasoning_budget": request.reasoning.budget,
        "preserve_reasoning": request.preserve_reasoning,
        "extra": request.extra,
    });
    insta::assert_json_snapshot!("first_request", pinned);
}
