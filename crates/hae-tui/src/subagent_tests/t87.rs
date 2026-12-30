//! T87 (test-RET2, `docs/bugs/T87-round.md`): T82-007 retried with quote shapes the fix does not
//! list. A failing test is a finding, ignored with its number.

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

/// Characters drawn as a double quote, or close enough to read as one, that T82-007's list
/// (`" “ ” „ ‟ ＂`) leaves as they are: modifier letter double prime, double prime, reversed
/// double prime, ditto mark, Hebrew gershayim, double acute, heavy ornament quotes, CJK double
/// prime quotes.
const LOOK_ALIKES: [char; 10] = ['ʺ', '″', '‶', '〃', '״', '˝', '❝', '❞', '〝', '〞'];

/// T87-010: a subagent's label closes its quotes with a look-alike of `"`. Expected: the `from`
/// line holds the harness's two quotes and nothing that reads as one.
#[test]
fn a_label_of_any_quote_shape_does_not_leave_its_quotes() {
    let mut drawn = Vec::new();
    for q in LOOK_ALIKES {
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
