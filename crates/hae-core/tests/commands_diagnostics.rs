//! CM4: `/trace` after a real turn, on the verdict fixture of `tests/verdict.rs` (a bash call
//! that writes one of two deliverables): the reply carries the same verdict the turn emitted.
//! The secret-leak tests run the binary: `crates/hae/tests/commands_diagnostics.rs`.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op};
use serde_json::json;

#[tokio::test]
async fn trace_shows_the_last_verdict_with_flags_and_gaps() {
    let mut h = Harness::start(
        vec![
            calls(&[("b", "bash", r#"{"command":"echo hi > f.txt"}"#)]),
            text("done"),
        ],
        hae_tools::ToolRegistry::with_builtins(),
        json!({"permission": "allow", "verify": {"deliverables": ["f.txt", "g.txt"]}}),
    )
    .await;
    let events = h.turn("go").await;
    let Some(AgentEvent::TurnVerdict { verdict }) = events.iter().rev().nth(1) else {
        panic!("{events:?}");
    };
    h.send(Op::Command {
        name: "trace".into(),
        args: String::new(),
    })
    .await;
    let (text, is_error, data) = loop {
        if let AgentEvent::CommandReply {
            text,
            is_error,
            data,
            ..
        } = recv(&mut h.handle).await
        {
            break (text, is_error, data);
        }
    };
    assert!(!is_error);
    assert_eq!(data, serde_json::to_value(verdict).unwrap());
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(verdict.summary.as_str()));
    assert!(
        text.contains("\nstep 1   change  f.txt  exit 0\n"),
        "{text}"
    );
    assert!(
        text.contains("\ncheck    none\nchanged  1 files\n"),
        "{text}"
    );
    assert!(
        text.contains("\nflags    deliverable_missing: g.txt\n"),
        "{text}"
    );
    assert!(text.ends_with("\ngaps     none"), "{text}");
}
