//! 0.3.2 MP1 (docs/design/V0.3.2-PART-B.md §5.2): how a server's prompts are listed and fetched,
//! against the stdio fixture. What a person sees and sends is `hae-core/tests/mcp_prompt.rs`.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use hae_config::McpServerConfig;
use hae_mcp::{McpManager, StatusUpdate};
use hae_protocol::McpStatus;
use tokio::sync::mpsc;

/// The manager of one server `name` with prompts, its environment `env` besides.
fn start(name: &str, env: &[(&str, &str)]) -> (McpManager, mpsc::UnboundedReceiver<StatusUpdate>) {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .ancestors()
        .nth(2)
        .unwrap()
        .join("examples/fixture_server");
    assert!(path.exists(), "build the fixture first: {}", path.display());
    let mut environment = BTreeMap::from([("HAE_FIXTURE_PROMPTS".to_owned(), "1".to_owned())]);
    environment.extend((env.iter()).map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    let server = McpServerConfig::Local {
        command: vec![path.display().to_string()],
        cwd: None,
        environment,
        enabled: true,
        timeout_ms: Some(30_000),
        options: Default::default(),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let servers = BTreeMap::from([(name.to_owned(), server)]);
    (
        McpManager::start(servers, vec![PathBuf::from("/tmp")], tx),
        rx,
    )
}

/// Waits until a status of the server came after which `done` holds.
async fn until(rx: &mut mpsc::UnboundedReceiver<StatusUpdate>, done: impl Fn() -> bool) {
    while !done() {
        let (_, status) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("a status")
            .expect("the manager runs");
        assert!(!matches!(status, McpStatus::Failed { .. }), "{status:?}");
    }
}

fn names(manager: &McpManager) -> Vec<String> {
    manager.prompts("fx").into_iter().map(|p| p.name).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn prompts_are_listed_capped_and_escaped() {
    let (manager, mut rx) = start("fx", &[("HAE_FIXTURE_PROMPTS", "many")]);
    until(&mut rx, || !manager.prompts("fx").is_empty()).await;
    let prompts = manager.prompts("fx");
    assert_eq!(prompts.len(), hae_mcp::prompts::MAX_PROMPTS);
    let of = |name: &str| prompts.iter().find(|p| p.name == name).unwrap();
    let args: Vec<_> = of("triage")
        .args
        .iter()
        .map(|a| (a.name.as_str(), a.required))
        .collect();
    assert_eq!(args, [("issue", true), ("note", false)]);
    let plan = &of("plan").summary;
    assert!(plan.starts_with("two\\u{1b}[2J BBB"), "{plan}");
    assert!(plan.contains("cut by hae"), "{plan}");
    assert!(plan.chars().count() < hae_mcp::prompts::MAX_SUMMARY + 50);
    let left_out = manager.prompts_left_out("fx");
    assert!(left_out.iter().any(|(_, why)| *why == "over 50 prompts"));
    assert!(left_out.len() <= 20, "{left_out:?}");
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_no_command_name_is_skipped() {
    let (manager, mut rx) = start("fx", &[]);
    until(&mut rx, || !manager.prompts("fx").is_empty()).await;
    assert_eq!(
        names(&manager),
        ["triage", "plan", "hostile", "large", "fail"]
    );
    let left_out = manager.prompts_left_out("fx");
    assert_eq!(left_out[0], ("release notes!".into(), "not a command name"));
    assert_eq!(left_out[1].1, "its name is over 64 characters");
    assert!(manager.prompt("fx", "release notes!").is_none());
    assert_eq!(manager.tool_names("fx").len(), 6, "its tools are there");
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_follows_list_changed() {
    let dir = tempfile::tempdir().unwrap();
    let on = dir.path().join("on");
    let (manager, mut rx) = start("fx", &[("HAE_FIXTURE_PROMPT_ON", on.to_str().unwrap())]);
    until(&mut rx, || !manager.prompts("fx").is_empty()).await;
    assert!(!names(&manager).contains(&"later".to_owned()));
    std::fs::write(&on, "").unwrap();
    // The new list is said with the server's status, so a front end hears of it.
    until(&mut rx, || names(&manager).contains(&"later".to_owned())).await;
    manager.shutdown().await;
}

/// A server's error is shown to a person: escaped, and without the key its definition holds.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_prompt_shows_no_key() {
    let key = "fixture-EXAMPLE-0not0a0key";
    let (manager, mut rx) = start("fx", &[("HAE_FIXTURE_API_KEY", key)]);
    until(&mut rx, || !manager.prompts("fx").is_empty()).await;
    let why = manager
        .prompt("fx", "fail")
        .unwrap()
        .get(&[])
        .await
        .unwrap_err();
    assert!(why.contains("no ***\\u{1b}"), "{why}");
    assert!(!why.contains(key), "{why}");
    manager.shutdown().await;
}
