//! T141-003 (test-SETP0): `expand_with` puts the arguments in (`$ARGUMENTS`, `$1`..`$9`) before it looks for
//! `` !`…` ``, while the trust item of a project command (`shell_substitutions`) and the page's confirmation look for
//! `` !` `` in the template as written. A template that spells the shell form around an argument (`` !$9`…` ``) is
//! then no trust item: a project's command runs its shell part with no Review. Harness of `trust.rs`; the shell part
//! only touches a file in the test's own folder.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use hae_config::LoadOptions;
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, Op};
use serde_json::json;

/// `/hello` of a project whose template is `template`, run with `arguments` and every trust item left pending.
/// Whether its shell part ran, and the events.
async fn run_project_command(template: &str, arguments: &str) -> (bool, Vec<AgentEvent>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    std::fs::write(
        root.join("hae.jsonc"),
        json!({"command": {"hello": {"template": template}}}).to_string(),
    )
    .unwrap();
    let vars: BTreeMap<String, String> = [
        ("HOME", "home"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
    ]
    .map(|(k, d)| (k.to_owned(), dir.path().join(d).display().to_string()))
    .into();
    let config = hae_config::load(&LoadOptions {
        cwd: root.clone(),
        global_dir: Some(dir.path().join("global")),
        env: vars,
        cli_overrides: None,
    })
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("ok")]);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: fake_tools(),
        start_mcp: true,
        store: SessionStore {
            dir: dir.path().join("sessions"),
        },
        resume: None,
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
        web: None,
        knowledge: None,
        team: None,
    };
    let mut h = Harness::from_deps(deps, provider, tmp).await;
    let mut events = settle_trust(&mut h, None).await;
    h.send(Op::RunCommand {
        name: "hello".into(),
        arguments: arguments.into(),
        attachments: Vec::new(),
    })
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = recv(&mut h.handle).await;
            let done = matches!(event, AgentEvent::TurnFinished { .. });
            events.push(event);
            if done {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out; events so far: {events:?}"));
    let ran = root.join("ran").exists();
    h.shutdown().await;
    (ran, events)
}

/// The control: the shell form as written waits in Review and does not run (`trust.rs` holds the same).
#[tokio::test]
async fn t141_a_project_shell_part_as_written_waits_in_review() {
    let (ran, events) = run_project_command("say: !`touch ran && echo hi`", "").await;
    assert!(!ran, "{events:?}");
}

#[tokio::test]
async fn t141_a_project_shell_part_spelled_around_an_argument_waits_in_review() {
    for (template, arguments) in [
        ("say: !$9`touch ran && echo hi`", ""),
        ("say: !$2`touch ran && echo hi`", "one"),
        ("say: !$ARGUMENTS`touch ran && echo hi`", ""),
    ] {
        let (ran, events) = run_project_command(template, arguments).await;
        assert!(
            !ran,
            "{template:?} with {arguments:?}: a project's shell part ran with no Review: {events:?}"
        );
    }
}

/// The fix's other half: an argument inside an approved or own shell part is one quoted word, never code, and an
/// argument's text makes no shell part.
#[tokio::test]
async fn t141_an_argument_is_data_in_and_around_a_shell_part() {
    let dir = tempfile::tempdir().unwrap();
    let command = hae_config::CommandConfig {
        template: r#"!`printf '[%s]' $1 "$2" '$3' \$1` !`printf '<%s>' $ARGUMENTS` $ARGUMENTS"#
            .into(),
        ..Default::default()
    };
    let arguments = "a;touch${IFS}ran $(touch${IFS}ran) '!`touch${IFS}ran`";
    let text = hae_core::expand_command(&command, arguments, dir.path())
        .await
        .unwrap();
    let words: Vec<&str> = arguments.split_whitespace().collect();
    assert_eq!(
        text,
        format!(
            "[{}][{}][{}][$1] <{arguments}> {arguments}",
            words[0], words[1], words[2]
        )
    );
    assert!(!dir.path().join("ran").exists());
}
