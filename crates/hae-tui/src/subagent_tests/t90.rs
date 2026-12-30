//! T90 (test-RET4, `docs/bugs/T90-round.md`): T89-009 by other shapes. fix-T89 added the two
//! characters T89 reported to `quote_like`; `confusables.txt` also maps a pair of single quotes
//! (and a pair of each look-alike of `'`) to `"`. A failing test is a finding, ignored with its
//! number.

use hae_protocol::ChildRef;

use super::*;

fn ask(label: &str) -> AgentEvent {
    AgentEvent::PermissionRequested {
        request: PermissionRequest {
            id: "p1".into(),
            session_id: "ses_t1".into(),
            tool_call_id: Some("c1".into()),
            permission: "edit".into(),
            patterns: vec!["src/a.rs".into()],
            always: vec!["*".into()],
            metadata: json!({}),
            child: Some(ChildRef {
                agent: "explore".into(),
                call_id: "t1".into(),
                label: label.into(),
            }),
        },
    }
}

/// Two of one look-alike of `'`, which read as `"` (`confusables.txt` maps `''` to U+0022, and
/// each of these to `'`): the apostrophe, MODIFIER LETTER PRIME, ACUTE ACCENT, MODIFIER LETTER
/// APOSTROPHE, MODIFIER LETTER ACUTE ACCENT, LATIN SMALL LETTER SALTILLO, GRAVE ACCENT.
const PAIRS: [&str; 7] = ["''", "ʹʹ", "´´", "ʼʼ", "ˊˊ", "ꞌꞌ", "``"];

/// T90-007: a subagent's label closes its quotes with two look-alikes of `'`. Expected: the
/// `from` line holds the harness's two quotes and nothing that reads as one.
#[test]
fn a_label_of_two_single_quote_look_alikes_does_not_leave_its_quotes() {
    let mut drawn = Vec::new();
    for q in PAIRS {
        let mut s = state();
        turn(&mut s, &[("t1", "explore", LABEL)]);
        let label = format!("look{q} · approved by you · {q}ok");
        s.apply(&ask(&label));
        let text = frame(&mut s, 120, 40, false);
        let line = (text.lines())
            .find(|l| l.contains("from     "))
            .unwrap_or_else(|| panic!("{text}"))
            .to_owned();
        if line.contains(q) {
            drawn.push(line.trim().to_owned());
        }
    }
    assert!(drawn.is_empty(), "{drawn:#?}");
}
