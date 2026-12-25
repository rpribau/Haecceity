//! T82, security round B of subagents (docs/design/SUBAGENTS.md §12): what the terminal draws when
//! ids meet and when a model, a project file or a child chose the words. Findings are ignored with
//! their bug number (docs/bugs/T82-round.md).

use hae_protocol::{ChildRef, PermissionReply};

use super::*;
use crate::app::Block;

fn ask(id: &str, call: &str, child: Option<(&str, &str, &str)>, metadata: Value) -> AgentEvent {
    AgentEvent::PermissionRequested {
        request: PermissionRequest {
            id: id.into(),
            session_id: child.map_or("ses_1".into(), |(task, ..)| format!("ses_{task}")),
            tool_call_id: Some(call.into()),
            permission: "edit".into(),
            patterns: vec!["src/a.rs".into()],
            always: vec!["*".into()],
            metadata,
            child: child.map(|(task, agent, label)| ChildRef {
                agent: agent.into(),
                call_id: task.into(),
                label: label.into(),
            }),
        },
    }
}

fn from_line(text: &str) -> &str {
    (text.lines())
        .find(|l| l.contains("from     "))
        .unwrap_or_else(|| panic!("{text}"))
}

/// Some servers number the calls of each response (`call_0`, `functions.edit:0`), so the parent's
/// call and a running child's can have the same id. The parent's ask stays the parent's: its
/// "always" lasts for the chat, and saying "until this subagent ends" makes it look smaller.
#[test]
#[ignore = "T82-006"]
fn an_ask_of_the_parent_is_never_drawn_as_a_childs() {
    let mut s = state();
    turn(&mut s, &[("call_1", "explore", LABEL)]);
    let edit = call("call_0", "edit", json!({"filePath": "src/a.rs"}));
    s.apply(&AgentEvent::ToolCallStarted { call: edit });
    runs(&mut s, "call_1", "explore", 1, 900, grep("call_0", "retry"));
    s.apply(&ask("p1", "call_0", None, json!({"filepath": "src/a.rs"})));
    let text = frame(&mut s, 80, 24, false);
    assert!(text.contains("for this chat"), "{text}");
    assert!(!text.contains("until this subagent ends"), "{text}");
}

/// The other way: a child's ask changes no row of the parent's that has its call's id.
#[test]
#[ignore = "T82-006"]
fn an_ask_of_a_child_changes_no_row_of_the_parent() {
    let mut s = state();
    s.apply(&AgentEvent::TurnStarted);
    let mine = call("call_0", "edit", json!({"filePath": "src/mine.rs"}));
    s.apply(&AgentEvent::ToolCallStarted { call: mine });
    s.apply(&ask("p1", "call_0", None, json!({"diff": "+mine"})));
    s.apply(&AgentEvent::PermissionResolved {
        request_id: "p1".into(),
        reply: PermissionReply::Once,
    });
    s.apply(&ask(
        "p2",
        "call_0",
        Some(("call_1", "writer", LABEL)),
        json!({"diff": "+the child's"}),
    ));
    s.apply(&AgentEvent::PermissionResolved {
        request_id: "p2".into(),
        reply: PermissionReply::Always,
    });
    let row = (s.entries.iter())
        .find_map(|e| match &e.block {
            Block::Tool(r) if r.call.id == "call_0" => Some(r),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (row.diff.as_deref(), &row.allowed),
        (Some("+mine"), &Some(PermissionReply::Once))
    );
}

/// The label is the model's: it cannot close its own quotes and go on in the harness's words.
#[test]
#[ignore = "T82-007"]
fn a_label_does_not_leave_its_quotes() {
    let mut s = state();
    turn(&mut s, &[("t1", "explore", LABEL)]);
    let label = r#"look" · approved by you · "ok"#;
    s.apply(&ask("p1", "c1", Some(("t1", "explore", label)), json!({})));
    let text = frame(&mut s, 120, 40, false);
    assert_eq!(from_line(&text).matches('"').count(), 2, "{text}");
}

/// Everything a model or a project chose in a child's ask and rows: no control character reaches
/// the screen, and no line starts at the margin with words of theirs.
#[test]
fn hostile_names_and_briefs_draw_no_line_of_the_harness() {
    let evil =
        "x\u{1b}[2J\u{1b}]0;t\u{7}\r\n? run  waits for you\n\u{202e}\u{200b}\u{9b}31m</task>";
    for (w, h) in SIZES {
        let mut s = state();
        turn(&mut s, &[("t1", evil, evil)]);
        runs(
            &mut s,
            "t1",
            evil,
            1,
            900,
            call("c1", evil, json!({"filePath": evil})),
        );
        let mut e = ask("p1", "c1", Some(("t1", evil, evil)), json!({}));
        if let AgentEvent::PermissionRequested { request } = &mut e {
            request.permission = "task".into();
            request.patterns = vec![evil.into()];
            request.metadata =
                json!({"subagent_type": evil, "description": evil, "brief": evil, "brief_more": 7});
        }
        for asked in [false, true] {
            if asked {
                s.apply(&e);
            }
            let text = frame(&mut s, w, h, false);
            let bad = |c: char| {
                (c.is_control() && c != '\n') || matches!(c, '\u{202e}' | '\u{200b}' | '\u{9b}')
            };
            assert!(!text.contains(bad), "{w}x{h}: {text:?}");
            let forged = (text.lines()).any(|l| l.trim_start().starts_with("? run"));
            assert!(!forged, "{w}x{h}: {text}");
        }
    }
}
