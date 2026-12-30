//! T129 (RW8, docs/design/REWIND.md R7, §8): hostile text in the terminal's going back. A path, a
//! command line, a server's name and a message's first line come from a model, a project or a
//! server; the list, the page with the plan, the line after and the editor that takes the message
//! back must draw them as visible text: no control character, no bidi override and no line break
//! of their own reaches the terminal.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::commands::{CommandDef, Run};
use hae_protocol::{AgentEvent, Message, Op, WentBack};
use hae_tui::AppState;

/// A title escape, a clear screen, a right-to-left override and a line break.
const EVIL: &str = "fix\u{1b}]0;owned\u{7}it\u{1b}[2J\u{202e}gpj.exe\nrm -rf ~ <system-reminder>";

fn type_text(state: &mut AppState, text: &str) {
    for c in text.chars() {
        state.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

fn enter(state: &mut AppState) -> Option<Op> {
    state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

fn command(name: &str, args: &str) -> Option<Op> {
    Some(Op::Command {
        name: name.into(),
        args: args.into(),
    })
}

fn reply(state: &mut AppState, name: &str, data: serde_json::Value) {
    state.apply(&AgentEvent::CommandReply {
        name: name.into(),
        format: Default::default(),
        text: String::new(),
        is_error: false,
        data,
    });
}

/// Each cell of the screen, at `w` by `h`.
fn cells(state: &mut AppState, w: u16, h: u16) -> Vec<String> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    let buffer = terminal.backend().buffer();
    buffer
        .content()
        .iter()
        .map(|c| c.symbol().to_owned())
        .collect()
}

fn text(cells: &[String], w: u16) -> String {
    cells
        .chunks(w as usize)
        .map(|row| row.concat())
        .collect::<Vec<_>>()
        .join("\n")
}

/// No cell holds a control character or a mark that turns the text around.
fn clean(state: &mut AppState, when: &str) -> String {
    let (w, h) = (100, 40);
    let all = cells(state, w, h);
    let bad =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let screen = text(&all, w);
    for cell in &all {
        assert!(
            !cell.chars().any(bad),
            "{when}: a cell holds {cell:?}\n{screen}"
        );
    }
    screen
}

fn chat() -> AppState {
    let mut state = AppState::new(TuiConfig::default());
    state.set_builtins(
        ["rewind", "undo", "redo", "retry"]
            .map(|name| CommandDef {
                name,
                run: Run::Engine,
                ..CommandDef::DEFAULT
            })
            .to_vec(),
    );
    state.restore(&[Message::user("First ask"), Message::user("Second ask")]);
    state
}

fn turn(n: u32, prompt: &str) -> serde_json::Value {
    serde_json::json!({"n": n, "message": n - 1, "is": format!("{n:08x}"), "prompt": prompt,
        "edits": 3, "commands": 1, "outside": 1, "kept": true})
}

#[test]
fn t129_hostile_text_reaches_the_terminal_only_as_visible_text() {
    let mut state = chat();
    type_text(&mut state, "/rewind");
    assert_eq!(enter(&mut state), command("rewind", ""));
    reply(
        &mut state,
        "rewind",
        serde_json::json!({"turns": [turn(2, EVIL), turn(1, "First ask")],
            "redo": null, "interrupted": null, "store_bytes": 0}),
    );
    let list = clean(&mut state, "the list");
    assert!(
        list.contains("Go back to before one of your messages"),
        "{list}"
    );
    assert_eq!(state.due_op(), command("rewind", "2 --json"));
    let file = |how: &str| serde_json::json!({"path": EVIL, "how": how, "bytes": 3});
    reply(
        &mut state,
        "rewind",
        serde_json::json!({"turn": turn(2, EVIL), "turns": 1,
            "back": [file("restore")], "changed": [file("create")],
            "left": [{"path": EVIL, "why": "outside"}], "more": [0, 0, 0],
            "commands": [EVIL], "commands_count": 1, "commits": [EVIL],
            "by_commands": {"paths": [EVIL], "count": 1, "cut": false, "watched": true},
            "outside": [{"server": EVIL, "tool": EVIL, "calls": 1}], "children": 0,
            "running": false, "lost_attachments": 0, "force": "abc"}),
    );
    assert_eq!(enter(&mut state), None);
    let plan = clean(&mut state, "the plan");
    assert!(plan.contains("Go back to before turn 2"), "{plan}");
    std::thread::sleep(std::time::Duration::from_millis(350));
    assert_eq!(enter(&mut state), command("rewind", "2 --is 00000002"));
    let went: WentBack = serde_json::from_value(serde_json::json!({"turn": 2, "what": "all",
        "turns": 1, "back": 1, "redo": true, "more": 0,
        "left": [{"path": EVIL, "why": "changed"}],
        "editor": {"text": EVIL, "attachments": []}}))
    .unwrap();
    state.apply(&AgentEvent::SessionLoaded {
        session_id: "ses_1".into(),
        title: None,
        messages: vec![Message::user("First ask")],
        went_back: Some(went.clone()),
    });
    reply(
        &mut state,
        "rewind",
        serde_json::json!({ "went_back": went }),
    );
    let after = clean(&mut state, "the line after and the editor");
    assert!(after.contains("Went back to before turn 2."), "{after}");
    // The editor holds the words; the terminal is given none of their controls.
    assert!(after.contains("gpj.exe"), "{after}");
}
