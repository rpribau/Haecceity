//! T118 (test-RT118, `docs/bugs/T118-round.md`): fix-T91r's T91-012 (the terminal draws an opened
//! `bash` output through `hae_protocol::text::visible_lines`) tried with characters and shapes the
//! fix's own test does not use: terminal control sequences (an erase, a hyperlink, a title), a
//! carriage return inside a line, and default-ignorable and blank characters beyond T91's eight; and
//! the same characters in the command the row names. A failing test is a finding, ignored with its
//! number.

use super::*;

/// What a command's output (written by the model, the project or a server) may hold.
const OUTPUT: [(&str, &str); 12] = [
    ("an erase of the screen (ESC [2J)", "\u{1b}[2J"),
    (
        "a hyperlink (OSC 8)",
        "\u{1b}]8;;https://t118.example/\u{7}",
    ),
    ("a window title (OSC 0)", "\u{1b}]0;t118\u{7}"),
    ("a carriage return inside a line", "\r"),
    ("U+034F COMBINING GRAPHEME JOINER", "\u{34f}"),
    ("U+115F HANGUL CHOSEONG FILLER", "\u{115f}"),
    ("U+180E MONGOLIAN VOWEL SEPARATOR", "\u{180e}"),
    ("U+3164 HANGUL FILLER", "\u{3164}"),
    ("U+FE0F VARIATION SELECTOR-16", "\u{fe0f}"),
    ("U+E0100 VARIATION SELECTOR-17", "\u{e0100}"),
    ("U+061C ARABIC LETTER MARK", "\u{61c}"),
    ("U+2066 LEFT-TO-RIGHT ISOLATE", "\u{2066}"),
];

/// The row's command and its opened output, each piece between `<` and `>`. Expected: no piece is
/// drawn as itself and none vanishes: each shown as its `\u{…}` escape (or `\r`).
#[test]
fn an_opened_bash_output_and_its_command_show_every_hidden_character() {
    let mut s = state();
    s.apply(&AgentEvent::TurnStarted);
    s.push(crate::app::Block::User(REQ.into()));
    let command = "cat t118\u{202e}txt.sh";
    s.apply(&AgentEvent::ToolCallStarted {
        call: call("b1", "bash", json!({ "command": command })),
    });
    // Two pieces a line: an opened output shows its first eight lines.
    let output: String = (OUTPUT.iter())
        .enumerate()
        .map(|(i, (_, piece))| format!("p{i}<{piece}>{}", if i % 2 == 1 { "\n" } else { " " }))
        .collect();
    s.apply(&AgentEvent::ToolCallFinished {
        call_id: "b1".into(),
        title: command.into(),
        output,
        is_error: false,
        metadata: json!({"exit": 0}),
    });
    let mut s = opened(s);
    let text = frame(&mut s, 160, 50, false);
    let mut wrong = Vec::new();
    if text.contains('\u{202e}') || !text.contains("\\u{202e}") {
        wrong.push("the command's U+202E".to_owned());
    }
    for (i, (what, piece)) in OUTPUT.iter().enumerate() {
        let Some(line) = text.lines().find(|l| l.contains(&format!("p{i}<"))) else {
            wrong.push(format!("{what}: its line is not drawn"));
            continue;
        };
        // This piece alone: from its mark to the next one.
        let at = line.find(&format!("p{i}<")).unwrap_or(0);
        let line = line[at..]
            .split(&format!("p{}<", i + 1))
            .next()
            .unwrap_or_default();
        let raw = (piece.chars())
            .filter(|c| c.is_control() || !c.is_ascii())
            .any(|c| line.contains(c));
        let shown = line.contains("\\u{") || line.contains("\\r");
        if raw || !shown {
            wrong.push(format!("{what}: drawn {line:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}\n{text}");
}
