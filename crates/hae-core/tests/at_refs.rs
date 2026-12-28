//! T42-006 variants: `@path` is read only from text the user typed or a command template holds,
//! never from a shell substitution's output, and a path outside the project raises the
//! `external_directory` ask the read tool raises.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionReply, TurnEnd};
use serde_json::json;

const SECRET: &str = "T42-OUTSIDE-SECRET";

/// A harness whose project has `inner.txt`, with `secret.txt` next to the project (outside).
async fn harness(script: Vec<Reply>, config: serde_json::Value) -> Harness {
    let h = Harness::start(script, fake_tools(), config).await;
    std::fs::write(h.dir.path().join("secret.txt"), format!("{SECRET}\n")).unwrap();
    std::fs::write(h.project().join("inner.txt"), "INNER-FILE\n").unwrap();
    h
}

/// Run `op`, answering every permission ask with `reply`; the asks' permissions and the events.
async fn run(h: &mut Harness, op: Op, reply: PermissionReply) -> (Vec<String>, Vec<AgentEvent>) {
    h.send(op).await;
    let mut asks = Vec::new();
    let events = h
        .collect(&mut |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asks.push(request.permission.clone());
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: reply.clone(),
                }]
            }
            _ => Vec::new(),
        })
        .await;
    (asks, events)
}

fn sent(h: &Harness) -> String {
    h.provider
        .requests()
        .iter()
        .map(|r| serde_json::to_string(&r.messages).unwrap())
        .collect()
}

fn command(name: &str) -> Op {
    Op::RunCommand {
        name: name.into(),
        arguments: String::new(),
        attachments: Vec::new(),
    }
}

#[tokio::test]
async fn shell_output_is_never_expanded_even_for_a_project_file() {
    let config = json!({"command": {"c": {"template": "Out: !`echo @inner.txt`"}}});
    let mut h = harness(vec![text("ok")], config).await;
    let (asks, _) = run(&mut h, command("c"), PermissionReply::Once).await;
    assert!(asks.is_empty(), "{asks:?}");
    let sent = sent(&h);
    assert!(sent.contains("Out: @inner.txt"), "verbatim: {sent}");
    assert!(!sent.contains("INNER-FILE"), "{sent}");
}

#[tokio::test]
async fn a_template_path_outside_the_project_asks_like_read() {
    let config = json!({"command": {"c": {"template": "Look: @../secret.txt and @inner.txt"}}});
    // rejected: the command does not run and nothing reaches the model
    let mut h = harness(vec![text("ok")], config.clone()).await;
    let (asks, events) = run(
        &mut h,
        command("c"),
        PermissionReply::Reject { feedback: None },
    )
    .await;
    assert_eq!(asks, ["external_directory"]);
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    assert!(h.provider.requests().is_empty());
    // allowed once: the file is read, as the read tool would after the same ask
    let mut h = harness(vec![text("ok")], config).await;
    let (asks, _) = run(&mut h, command("c"), PermissionReply::Once).await;
    assert_eq!(asks, ["external_directory"]);
    let sent = sent(&h);
    assert!(
        sent.contains(SECRET) && sent.contains("INNER-FILE"),
        "{sent}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_inside_the_project_to_a_file_outside_asks_too() {
    let config = json!({"command": {"c": {"template": "Look: @link.txt"}}});
    let mut h = harness(vec![text("ok")], config).await;
    std::os::unix::fs::symlink(
        h.dir.path().join("secret.txt"),
        h.project().join("link.txt"),
    )
    .unwrap();
    let (asks, events) = run(
        &mut h,
        command("c"),
        PermissionReply::Reject { feedback: None },
    )
    .await;
    assert_eq!(asks, ["external_directory"]);
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    assert!(h.provider.requests().is_empty());
}

#[tokio::test]
async fn a_typed_path_outside_the_project_asks_and_a_rejection_leaves_it_out() {
    let mut h = harness(vec![text("ok"), text("ok")], json!({})).await;
    let input = || Op::UserInput {
        text: "compare @../secret.txt with @inner.txt".into(),
        attachments: Vec::new(),
    };
    let (asks, _) = run(&mut h, input(), PermissionReply::Reject { feedback: None }).await;
    assert_eq!(asks, ["external_directory"]);
    let first = serde_json::to_string(&h.provider.requests()[0].messages).unwrap();
    assert!(!first.contains(SECRET), "{first}");
    assert!(first.contains("INNER-FILE"), "{first}");
    let (asks, _) = run(&mut h, input(), PermissionReply::Once).await;
    assert_eq!(asks, ["external_directory"]);
    let second = serde_json::to_string(&h.provider.requests()[1].messages).unwrap();
    assert!(second.contains(SECRET), "{second}");
}
