//! SA6: the person's path in the terminal (docs/design/SUBAGENTS.md §8.1, §8.2; the approved
//! SA7a frames `task-typed`, `task-runs`, `task-help`, `at-agent`, `at-file`): the composer's
//! words, `@<subagent>` before Enter, `/task` in the palette, `by you` on the running row, and
//! the typed request after a resume (W13).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_config::TuiConfig;
use hae_protocol::commands::{Class, CommandDef, Group, Run};
use hae_protocol::{AgentEvent, Message, Op, ToolCall};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;

use crate::AppState;
use crate::theme::{self, Depth, Look, Motion, Theme};

/// Core's `/task` as `hae_core::commands::builtin_commands` defines it.
const TASK: CommandDef = CommandDef {
    name: "task",
    summary: "run one task in a subagent",
    args: "[@agent] <what to find>",
    takes_args: true,
    group: Group::Session,
    class: Class::Prompt,
    run: Run::Turn,
    ..CommandDef::DEFAULT
};

fn state() -> AppState {
    let mut s = AppState::new(TuiConfig::default());
    s.set_builtins(vec![TASK]);
    s.set_subagents(
        vec![("explore".into(), true), ("docs".into(), false)],
        std::env::temp_dir().join("hae-sa6-no-such-dir"),
    );
    s.apply(&AgentEvent::SessionStarted {
        protocol_version: hae_protocol::PROTOCOL_VERSION,
        session_id: "ses_1".into(),
        agent: "build".into(),
        model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
        thinking: true,
        reasoning_budget: None,
    });
    s
}

fn typed(s: &mut AppState, text: &str) {
    for c in text.chars() {
        s.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

fn enter(s: &mut AppState) -> Option<Op> {
    s.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

fn frame(s: &mut AppState, w: u16, h: u16) -> String {
    let look = Look {
        theme: Theme::Dark,
        depth: Depth::None,
        ascii: false,
        motion: Motion::Full,
        reader: false,
    };
    theme::with_look(look, || {
        for e in &mut s.entries {
            e.cache = None;
        }
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| s.render(f)).unwrap();
        let buf = t.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..h {
            let line: String = (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    })
}

/// The line of the approved frame `subagent-<name>-80x24.txt` that contains `words`.
fn mock_line(name: &str, words: &str) -> Option<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/tui-mock"); // public-tree: optional
    let mock = std::fs::read_to_string(format!("{dir}/subagent-{name}-80x24.txt")).ok()?;
    mock.lines()
        .find(|l| l.contains(words))
        .map(|l| l.trim_end().to_owned())
}

fn line_with(frame: &str, words: &str) -> String {
    (frame.lines())
        .find(|l| l.contains(words))
        .unwrap_or_else(|| panic!("no line with {words:?} in\n{frame}"))
        .trim_end()
        .to_owned()
}

#[test]
fn the_composer_offers_files_or_subagents() {
    let mut s = state();
    let f = frame(&mut s, 120, 40);
    assert!(
        f.contains("▌ Ask · / commands · @ files or subagents · ? keys"),
        "{f}"
    );
}

#[test]
fn at_a_subagent_says_what_enter_does() {
    let mut s = state();
    typed(&mut s, "@explore which tests cover the upload retry?");
    let f = frame(&mut s, 80, 24);
    let line = line_with(&f, "enter runs this");
    assert_eq!(line, "  enter runs this in subagent explore (read-only)");
    if let Some(mock) = mock_line("18-at-agent", "enter runs this") {
        assert_eq!(line, mock);
    }
    // a writing agent says nothing about read-only; an `@` word that is no subagent, nothing
    let mut s = state();
    typed(&mut s, "@docs what do they promise?");
    assert!(frame(&mut s, 80, 24).contains("  enter runs this in subagent docs\n"));
    let mut s = state();
    typed(&mut s, "@nobody hello");
    assert!(!frame(&mut s, 80, 24).contains("enter runs this"));
    let mut s = state();
    typed(&mut s, "look at @explore");
    assert!(!frame(&mut s, 80, 24).contains("enter runs this"));
}

#[test]
fn at_a_file_of_that_name_says_it_stays_a_file() {
    let dir = std::env::temp_dir().join(format!("hae-sa6-at-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("explore"), "notes").unwrap();
    let mut s = state();
    s.set_subagents(vec![("explore".into(), true)], dir.clone());
    typed(&mut s, "@explore which tests cover the upload retry?");
    let f = frame(&mut s, 80, 24);
    let line = line_with(&f, "is a file here");
    assert_eq!(
        line,
        "  @explore is a file here; /task @explore runs the subagent"
    );
    if let Some(mock) = mock_line("19-at-file", "is a file here") {
        assert_eq!(line, mock);
    }
    // sent, it is a plain message: no `by you` on a task call of that turn
    assert_eq!(
        enter(&mut s),
        Some(Op::UserInput {
            text: "@explore which tests cover the upload retry?".into(),
            attachments: Vec::new()
        })
    );
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::ToolCallStarted {
        call: person_call("call_person_0123456789abcdef"),
    });
    assert!(!frame(&mut s, 120, 40).contains("by you"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn task_in_the_palette_shows_its_arguments_and_what_it_does() {
    let mut s = state();
    typed(&mut s, "/ta");
    let f = frame(&mut s, 80, 24);
    // the product's palette grid (two spaces after the widest name; the mock draws three)
    assert!(
        f.contains("▌ /task [@agent] <what to find>  run one task in a subagent"),
        "{f}"
    );
    let note: Vec<&str> = (f.lines())
        .skip_while(|l| !l.starts_with("▌ /task"))
        .skip(2)
        .take_while(|l| !l.is_empty())
        .map(str::trim)
        .collect();
    assert_eq!(
        note.join(" "),
        "Runs in explore, the read-only search subagent, unless you name another with @. Its \
         report goes to the model, which answers you."
    );
    // with other rows the palette is as before
    let mut s = state();
    typed(&mut s, "/");
    assert!(!frame(&mut s, 120, 40).contains("Runs in explore"));
}

fn person_call(id: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "task".into(),
        arguments:
            json!({"prompt": "where is the Retry-After header parsed?", "subagent_type": "explore"})
                .to_string(),
    }
}

#[test]
fn the_persons_task_row_says_by_you_while_it_runs() {
    let mut s = state();
    typed(&mut s, "/task where is the Retry-After header parsed?");
    assert_eq!(
        enter(&mut s),
        Some(Op::RunCommand {
            name: "task".into(),
            arguments: "where is the Retry-After header parsed?".into(),
            attachments: Vec::new()
        })
    );
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::ToolCallStarted {
        call: person_call("call_person_0123456789abcdef"),
    });
    s.apply(&AgentEvent::Subagent {
        parent_call_id: "call_person_0123456789abcdef".into(),
        session_id: "ses_child".into(),
        agent: "explore".into(),
        start: None,
        event: Box::new(AgentEvent::TurnStarted),
    });
    let f = frame(&mut s, 80, 24);
    assert!(
        f.contains("  /task where is the Retry-After header parsed?"),
        "{f}"
    );
    let row = line_with(&f, "explore  where is the Retry-After header parsed?");
    assert!(row.ends_with("read-only · 0s · by you"), "{row}");
    if let Some(mock) = mock_line("16-task-runs", "by you") {
        assert_eq!(row.replace("0s", "5s"), mock);
    }

    // A model's call named like the engine's, in a turn the person did not start with `/task`.
    let mut s = state();
    typed(&mut s, "where is it?");
    enter(&mut s);
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::ToolCallStarted {
        call: person_call("call_person_0123456789abcdef"),
    });
    assert!(!frame(&mut s, 80, 24).contains("by you"));

    // `@explore …` typed is the same path.
    let mut s = state();
    typed(&mut s, "@explore where is the Retry-After header parsed?");
    enter(&mut s);
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::ToolCallStarted {
        call: person_call("call_person_0123456789abcdef"),
    });
    assert!(frame(&mut s, 80, 24).contains("by you"));
}

#[test]
fn a_resumed_task_turn_shows_what_the_person_typed() {
    let mut s = state();
    s.restore(&[Message::user("Run this in the subagent explore and answer from its report:\nwhere is the Retry-After header parsed?")]);
    let f = frame(&mut s, 80, 24);
    assert!(
        f.contains("  /task @explore where is the Retry-After header parsed?"),
        "{f}"
    );
    assert!(!f.contains("Run this in the subagent"));
}
