//! 0.3.2 B0 (docs/design/V0.3.2-PART-B.md §4.1, `[B2]`): a prompt that waits for the running turn is
//! withdrawn or edited by its number, and is changed or started, never both.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use futures::future::BoxFuture;
use hae_core::EngineDeps;
use hae_protocol::{AgentEvent, AttachRef, Message, Op, QueueChange, TurnEnd};
use hae_provider::ChatRequest;
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use tokio::sync::Notify;

const REFUSED: &str = "changing a waiting prompt is a person's act: not taken here";

fn input(text: &str) -> Op {
    Op::UserInput {
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn change(nth: u64, text: Option<&str>) -> Op {
    Op::ChangeQueued {
        nth,
        text: text.map(str::to_owned),
    }
}

/// `hold`: runs until the test lets it go, so the turn is running for as long as the test needs.
#[derive(Default)]
struct HoldTool {
    running: AtomicUsize,
    go: Notify,
}

impl Tool for HoldTool {
    fn name(&self) -> &str {
        "hold"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        hae_protocol::ToolDefinition {
            name: "hold".into(),
            description: "test tool hold".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.running.fetch_add(1, Ordering::SeqCst);
            self.go.notified().await;
            Ok(ToolOutput {
                title: "hold".into(),
                output: "held".into(),
                metadata: Value::Null,
            })
        })
    }
}

impl HoldTool {
    /// Waits until it was started `times` times.
    async fn runs(&self, times: usize) {
        tokio::time::timeout(Duration::from_secs(20), async {
            while self.running.load(Ordering::SeqCst) < times {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the turn is running");
    }
}

/// A chat whose first turn, prompt 1, waits in `hold`; the next requests answer `ok`.
async fn held(config_write: bool) -> (Harness, Arc<HoldTool>) {
    held_with(config_write, Vec::new()).await
}

async fn held_with(config_write: bool, then: Vec<Reply>) -> (Harness, Arc<HoldTool>) {
    let hold = Arc::new(HoldTool::default());
    let mut tools = ToolRegistry::with_builtins();
    tools.register(hold.clone()).unwrap();
    let mut script = vec![calls(&[("h", "hold", "{}")])];
    script.extend(then);
    script.extend((0..5).map(|_| text("ok")));
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = EngineDeps {
        config_write,
        ..deps(
            dir.path(),
            provider.clone(),
            tools,
            json!({"permission": {"*": "allow"}}),
        )
    };
    let h = Harness::from_deps(deps, provider, dir).await;
    h.send(input("first")).await;
    hold.runs(1).await;
    (h, hold)
}

/// The next `QueueChanged`, or the text of an `Error`.
async fn answer(h: &mut Harness) -> Result<(u64, QueueChange, Option<String>), String> {
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::QueueChanged { nth, change, text } => return Ok((nth, change, text)),
            AgentEvent::Error { message } => return Err(message),
            _ => {}
        }
    }
}

/// Lets the first turn go and reads `turns` whole turns.
async fn finish(h: &mut Harness, hold: &HoldTool, turns: usize) -> Vec<AgentEvent> {
    hold.go.notify_one();
    let mut events = Vec::new();
    for _ in 0..turns {
        let turn = h.collect(&mut |_| Vec::new()).await;
        assert_eq!(finish_reason(&turn), TurnEnd::Completed);
        events.extend(turn);
    }
    events
}

/// The person's words of a request, without what the engine added under them.
fn asked(request: &ChatRequest) -> Vec<String> {
    (request.messages.iter())
        .filter_map(|m| match m {
            Message::User { content, .. } => content.lines().next().map(str::to_owned),
            _ => None,
        })
        .collect()
}

/// What the person asked in the whole chat, in order: read from its last request.
fn chat(h: &Harness) -> Vec<String> {
    asked(h.provider.requests().last().unwrap())
}

/// Nothing else is queued: the next turn is the one asked for now.
async fn and_nothing_waits(h: &mut Harness) {
    let before = h.provider.requests().len();
    h.turn("last").await;
    assert_eq!(h.provider.requests().len(), before + 1);
    assert_eq!(chat(h).last().unwrap(), "last");
}

#[tokio::test]
async fn a_withdrawn_prompt_never_starts_a_turn() {
    let (mut h, hold) = held(true).await;
    h.send(input("second")).await;
    h.send(change(2, None)).await;
    assert_eq!(answer(&mut h).await, Ok((2, QueueChange::Withdrawn, None)));
    finish(&mut h, &hold, 1).await;
    and_nothing_waits(&mut h).await;
    assert_eq!(chat(&h), ["first", "last"]);
}

#[tokio::test]
async fn of_two_equal_prompts_the_one_named_is_withdrawn_and_the_other_runs() {
    let (mut h, hold) = held(true).await;
    for name in ["one.txt", "two.txt"] {
        std::fs::write(h.project().join(name), format!("IN {name}")).unwrap();
        h.send(Op::UserInput {
            text: "look".into(),
            attachments: vec![AttachRef::Path { path: name.into() }],
        })
        .await;
    }
    h.send(change(2, None)).await;
    assert_eq!(answer(&mut h).await, Ok((2, QueueChange::Withdrawn, None)));
    finish(&mut h, &hold, 2).await;
    let sent = format!("{:?}", h.provider.requests().last().unwrap().messages);
    assert!(
        sent.contains("IN two.txt") && !sent.contains("IN one.txt"),
        "{sent}"
    );
    and_nothing_waits(&mut h).await;
    assert_eq!(chat(&h), ["first", "look", "last"]);
}

#[tokio::test]
async fn an_edited_prompt_starts_with_the_new_text_in_its_old_place() {
    let (mut h, hold) = held(true).await;
    h.send(input("second")).await;
    h.send(input("third")).await;
    // Two tabs: the last edit stands.
    for text in ["the second, changed", "the second, changed again"] {
        h.send(change(2, Some(text))).await;
        assert_eq!(
            answer(&mut h).await,
            Ok((2, QueueChange::Edited, Some(text.into())))
        );
    }
    // Nothing in it: refused, and the edit before it stands.
    h.send(change(2, Some(" \n"))).await;
    assert_eq!(
        answer(&mut h).await,
        Err("a waiting prompt cannot be changed to nothing: remove it instead".into())
    );
    finish(&mut h, &hold, 3).await;
    assert_eq!(chat(&h), ["first", "the second, changed again", "third"]);
}

#[tokio::test]
async fn an_edited_prompt_keeps_its_attachments() {
    let (mut h, hold) = held(true).await;
    for name in ["plan.md", "typed.md"] {
        std::fs::write(h.project().join(name), format!("IN {name}")).unwrap();
    }
    h.send(Op::UserInput {
        text: "read it".into(),
        attachments: vec![AttachRef::Path {
            path: "plan.md".into(),
        }],
    })
    .await;
    // An `@` of the new text is read when the turn starts, like any typed one.
    h.send(change(2, Some("read both, @typed.md too"))).await;
    assert!(answer(&mut h).await.is_ok());
    let events = finish(&mut h, &hold, 2).await;
    let sent = format!("{:?}", h.provider.requests().last().unwrap().messages);
    assert!(sent.contains("read both, @typed.md too") && !sent.contains("read it"));
    assert!(
        sent.contains("IN plan.md") && sent.contains("IN typed.md"),
        "{sent}"
    );
    let attached = events.iter().find_map(|e| match e {
        AgentEvent::Attached { attachments } => Some(attachments.len()),
        _ => None,
    });
    assert_eq!(attached, Some(2));
}

#[tokio::test]
async fn a_prompt_that_started_cannot_be_changed_and_says_so() {
    let (mut h, hold) = held(true).await;
    for late in [change(1, Some("something else")), change(1, None)] {
        h.send(late).await;
        assert_eq!(answer(&mut h).await, Ok((1, QueueChange::Started, None)));
    }
    finish(&mut h, &hold, 1).await;
    and_nothing_waits(&mut h).await;
    assert_eq!(chat(&h), ["first", "last"]);
}

/// The person's own prompt still runs, as it was typed.
async fn refused(config_write: bool) {
    let (mut h, hold) = held(config_write).await;
    h.send(input("second")).await;
    for not_theirs in [change(2, None), change(2, Some("mine"))] {
        h.send(not_theirs).await;
        assert_eq!(answer(&mut h).await, Err(REFUSED.into()));
    }
    finish(&mut h, &hold, 2).await;
    assert_eq!(chat(&h), ["first", "second"]);
}

#[tokio::test]
async fn a_change_under_a_session_or_from_an_auto_slot_is_refused() {
    refused(false).await;
    // The mark is this process's environment: the same test program, started as a session's child.
    let run = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "marked_child_refuses_a_change", "--ignored"])
        .env(hae_protocol::UNDER_SESSION, "1")
        .output()
        .await
        .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && out.contains("1 passed"), "{out}");
}

#[tokio::test]
#[ignore = "run by a_change_under_a_session_or_from_an_auto_slot_is_refused, with the mark set"]
async fn marked_child_refuses_a_change() {
    if std::env::var_os(hae_protocol::UNDER_SESSION).is_some() {
        refused(true).await;
    }
}

/// A steer sent when no turn runs is a message on the same channel. It takes no number: the prompt
/// that waits behind it is the second, as the host counted.
#[tokio::test]
async fn a_message_made_from_a_steer_has_no_number() {
    let (mut h, hold) = held_with(true, vec![text("ok"), calls(&[("i", "hold", "{}")])]).await;
    finish(&mut h, &hold, 1).await;
    h.send(Op::Steer {
        text: "a message".into(),
        attachments: Vec::new(),
    })
    .await;
    hold.runs(2).await;
    h.send(input("second")).await;
    h.send(change(2, None)).await;
    assert_eq!(answer(&mut h).await, Ok((2, QueueChange::Withdrawn, None)));
    finish(&mut h, &hold, 1).await;
    and_nothing_waits(&mut h).await;
    assert_eq!(chat(&h), ["first", "a message", "last"]);
}

/// AT4's `[A11]` holds with numbered prompts: a steer that comes when the loop is over (the turn's
/// check runs) is the next turn, before the queue; the queue keeps its numbers.
#[tokio::test]
async fn a_steer_left_over_still_goes_before_the_queue() {
    let check = "touch checking; while [ ! -f go ]; do sleep 0.02; done";
    let config = json!({"verify": {"command": check}});
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new((0..5).map(|_| text("ok")).collect());
    let deps = EngineDeps {
        config_write: true,
        ..deps(dir.path(), provider.clone(), fake_tools(), config)
    };
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let project = h.project();
    h.send(input("first")).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while !project.join("checking").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the check is running");
    h.send(input("second")).await;
    h.send(input("third")).await;
    h.send(Op::Steer {
        text: "late".into(),
        attachments: Vec::new(),
    })
    .await;
    // Prompt 2, not the steer that came after it on the same channel.
    h.send(change(2, None)).await;
    assert_eq!(answer(&mut h).await, Ok((2, QueueChange::Withdrawn, None)));
    std::fs::write(project.join("go"), "").unwrap();
    for _ in 0..3 {
        h.collect(&mut |_| Vec::new()).await;
    }
    assert_eq!(chat(&h), ["first", "late", "third"]);
}
