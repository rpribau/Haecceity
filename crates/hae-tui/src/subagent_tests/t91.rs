//! T91 (test-RET5, `docs/bugs/T91-round.md`): T90-004's rule ("every text an editor, the page or
//! the terminal shows from a diff or a tool result has its hidden characters made visible by the
//! one shared rule") by another surface. The terminal draws a `bash` result's output, opened with
//! ctrl+o, through the markdown cell splitter, which drops controls and bidi marks and keeps every
//! other hidden character as itself. A failing test is a finding, ignored with its number.

use super::*;

/// TAG R, U, N, ZERO WIDTH SPACE, SOFT HYPHEN, BYTE ORDER MARK, WORD JOINER, and a bidi override
/// (dropped, not shown: the person cannot tell it was there).
const HIDDEN: [char; 8] = [
    '\u{E0052}',
    '\u{E0055}',
    '\u{E004E}',
    '\u{200B}',
    '\u{00AD}',
    '\u{FEFF}',
    '\u{2060}',
    '\u{202E}',
];

/// A `bash` call whose output holds [`HIDDEN`], opened (ctrl+o). Expected: each drawn escaped
/// (`\u{200b}`), as `hae_protocol::text::visible_lines` does for the page and the editor.
#[test]
fn an_opened_bash_output_shows_its_hidden_characters() {
    let mut s = state();
    s.apply(&AgentEvent::TurnStarted);
    s.push(crate::app::Block::User(REQ.into()));
    s.apply(&AgentEvent::ToolCallStarted {
        call: call("b1", "bash", json!({"command": "cat notes.txt"})),
    });
    let output: String = std::iter::once("visible".to_owned())
        .chain(HIDDEN.iter().map(|c| format!("[{c}]")))
        .collect();
    s.apply(&AgentEvent::ToolCallFinished {
        call_id: "b1".into(),
        title: "cat notes.txt".into(),
        output,
        is_error: false,
        metadata: json!({"exit": 0}),
    });
    let mut s = opened(s);
    let text = frame(&mut s, 120, 40, false);
    assert!(text.contains("visible"), "the output is not drawn:\n{text}");
    let not_shown: Vec<String> = (HIDDEN.iter())
        .filter(|c| !text.contains(&format!("\\u{{{:x}}}", **c as u32)))
        .map(|c| format!("U+{:04X}", *c as u32))
        .collect();
    assert!(
        not_shown.is_empty(),
        "drawn as themselves or dropped, not escaped: {not_shown:?}\n{text}"
    );
}
