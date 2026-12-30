//! T89 (test-RET3, `docs/bugs/T89-round.md`): T87-010 retried with look-alikes of `"` that its
//! list does not hold. A failing test is a finding, ignored with its number.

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

/// Unicode's own confusables of `"` (`confusables.txt` maps both to U+0022) that `quote_like`
/// does not list: U+1CD3 VEDIC SIGN NIHSHVASA and U+05F2 HEBREW LIGATURE YIDDISH DOUBLE YOD.
const MISSED: [char; 2] = ['\u{1cd3}', '\u{5f2}'];

/// T89-009: a subagent's label still closes its quotes with a confusable of `"` the list of
/// T87-010 does not hold. Expected: the `from` line holds the harness's two quotes and nothing
/// that Unicode calls the same character.
#[test]
fn a_label_of_a_confusable_quote_does_not_leave_its_quotes() {
    let mut drawn = Vec::new();
    for q in MISSED {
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
