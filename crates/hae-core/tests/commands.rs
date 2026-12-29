//! CMD-P0: `Op::Command` through a running engine: one `CommandReply` per op, `Busy::Now`
//! commands answered while a turn runs, the front end's commands in `/help`, and the
//! unknown-command suggestions of `Op::RunCommand`.

mod common;

use std::sync::Arc;

use common::*;
use hae_protocol::commands::{CommandDef, Surfaces};
use hae_protocol::{AgentEvent, Op};
use serde_json::json;

const SCREEN: CommandDef = CommandDef {
    name: "screen-only",
    summary: "a front-end command",
    surfaces: Surfaces::TUI,
    ..CommandDef::DEFAULT
};

fn command(name: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: String::new(),
    }
}

async fn reply(h: &mut Harness) -> (String, String, bool) {
    loop {
        if let AgentEvent::CommandReply {
            name,
            text,
            is_error,
            ..
        } = recv(&mut h.handle).await
        {
            return (name, text, is_error);
        }
    }
}

#[tokio::test]
async fn now_commands_answer_during_a_turn_and_help_lists_the_front_ends() {
    let wait = Arc::new(WaitTool::default());
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("w1", "wait", "{}")]), text("done")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        registry(vec![wait.clone()]),
        json!({}),
    );
    deps.commands = vec![SCREEN];
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    loop {
        if let AgentEvent::ToolCallStarted { .. } = recv(&mut h.handle).await {
            break;
        }
    }
    // the turn is blocked in `wait`: `/help` (Busy::Now) still answers
    h.send(command("HELP")).await;
    let (name, text, error) = reply(&mut h).await;
    assert_eq!((name.as_str(), error), ("help", false));
    assert!(
        text.contains("  /screen-only  a front-end command [tui]"),
        "{text}"
    );
    assert!(text.contains("  /pwd  show the project root"), "{text}");
    h.send(Op::Interrupt).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(matches!(
        finish_reason(&events),
        hae_protocol::TurnEnd::Interrupted
    ));
    // idle: an unknown name and a front-end command answer one error each
    h.send(command("verison")).await;
    let (_, text, error) = reply(&mut h).await;
    assert!(error && text.contains("did you mean /version?"), "{text}");
    h.send(command("screen_only")).await;
    assert_eq!(
        reply(&mut h).await,
        (
            "screen-only".into(),
            "/screen-only is not available here".into(),
            true
        )
    );
    // a custom-command miss suggests too
    h.send(Op::RunCommand {
        name: "pdw".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    })
    .await;
    loop {
        if let AgentEvent::Error { message } = recv(&mut h.handle).await {
            assert!(
                message.starts_with("unknown command /pdw; did you mean /btw, /new, /pwd?"),
                "{message}"
            );
            break;
        }
    }
    h.shutdown().await;
}
