//! 0.3.2 TT2 (docs/design/V0.3.2-PART-B.md §10.2): the chat for a screen reader.

use super::*;
use crate::theme::{self, Look};

const READER: Look = Look {
    reader: true,
    ..theme::PLAIN
};

fn reading<R>(f: impl FnOnce() -> R) -> R {
    theme::with_look(READER, f)
}

/// The frame at 80x24, checked by `assert_plain`.
fn frame(s: &mut AppState) -> String {
    frame_at(s, 80, 24)
}

fn frame_at(s: &mut AppState, w: u16, h: u16) -> String {
    reading(|| theme::assert_plain(screen(s, w, h).backend().buffer()))
}

/// Its lines that hold something.
fn said(s: &mut AppState) -> Vec<String> {
    let rows = |f: String| f.lines().map(|l| l.trim_end().to_owned()).collect();
    let mut rows: Vec<String> = rows(frame(s));
    rows.retain(|l| !l.is_empty());
    rows
}

fn chat() -> (AppState, Clock) {
    let mut s = state();
    let clock = Clock::install(&mut s);
    // as `run_with_state` starts it
    s.show_thinking = false;
    session(&mut s);
    (s, clock)
}

fn send(s: &mut AppState, text: &str) {
    typed(s, text);
    s.handle_key(key(KeyCode::Enter));
    s.apply(&AgentEvent::TurnStarted);
}

fn starts(s: &mut AppState, id: &str, name: &str, args: serde_json::Value) {
    s.apply(&AgentEvent::ToolCallStarted {
        call: call(id, name, args),
    });
}

fn ends(s: &mut AppState, id: &str, title: &str, is_error: bool, exit: serde_json::Value) {
    s.apply(&AgentEvent::ToolCallFinished {
        call_id: id.into(),
        title: title.into(),
        output: "output".into(),
        is_error,
        metadata: exit,
    });
}

fn says(s: &mut AppState, text: &str) {
    s.apply(&AgentEvent::TextDelta { text: text.into() });
}

fn asks(s: &mut AppState, request: PermissionRequest) {
    s.apply(&AgentEvent::PermissionRequested { request });
}

fn publish(always: &[&str]) -> PermissionRequest {
    PermissionRequest {
        patterns: vec!["cargo publish".into()],
        always: always.iter().map(|a| a.to_string()).collect(),
        ..request(
            "p1",
            Some("b1"),
            "bash",
            json!({"command": "cargo publish"}),
        )
    }
}

/// The mock's frame, its lines that hold something. The status line is the product's own. The frames are
/// copies of the approved mock's 80x24 ascii frames (part B, 20 to 22), verbatim, in tests/fixtures.
fn mock(name: &str) -> Vec<String> {
    let path = format!(
        "{}/tests/fixtures/partb-{name}-80x24-ascii.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    (text.lines().filter(|l| !l.is_empty()).map(str::to_owned)).collect()
}

fn without_status(mut lines: Vec<String>) -> Vec<String> {
    let before = lines.len();
    lines.retain(|l| !l.starts_with("Status: "));
    assert_eq!(lines.len() + 1, before, "one status line: {lines:?}");
    lines
}

const WAITS: &str = "Make the export wait and try again when the server says it is busy.";

#[test]
fn it_implies_reduced_motion_and_ascii() {
    let look = |on: bool, var: Option<&str>| {
        let config = TuiConfig {
            screen_reader: on,
            ascii: Some(false),
            motion: Some("full".into()),
            ..TuiConfig::default()
        };
        let var = var.map(str::to_owned);
        theme::detect(&config, &|k: &str| match k {
            "HAE_SCREEN_READER" => var.clone(),
            "LANG" => Some("en_US.UTF-8".into()),
            _ => None,
        })
    };
    for on in [look(true, None), look(false, Some("1"))] {
        assert!(on.reader && on.ascii && on.motion == theme::Motion::Reduced);
    }
    for off in [look(false, None), look(false, Some("0"))] {
        assert!(!off.reader && !off.ascii && off.motion == theme::Motion::Full);
    }
}

/// Every state that moves by itself without the setting: a command, an answer that comes, a retry, an
/// ask whose keys go live. Two frames seconds apart are the same buffer and the tick asks for none.
#[test]
fn with_a_screen_reader_no_cell_changes_between_events() {
    type Step = fn(&mut AppState);
    let steps: [Step; 5] = [
        |s| starts(s, "b1", "bash", json!({"command": "cargo test"})),
        |s| asks(s, publish(&["cargo publish *"])),
        |s| assert_eq!(s.handle_key(key(KeyCode::Tab)), None),
        |s| {
            s.apply(&AgentEvent::PermissionResolved {
                request_id: "p1".into(),
                reply: PermissionReply::Once,
            });
            says(s, "First line.\nSecond li");
        },
        |s| {
            s.apply(&AgentEvent::Retrying {
                attempt: 2,
                delay_ms: 30_000,
                message: "busy".into(),
            });
        },
    ];
    let (mut s, clock) = chat();
    send(&mut s, WAITS);
    for (i, step) in steps.iter().enumerate() {
        step(&mut s);
        reading(|| {
            let first = screen(&mut s, 80, 24).backend().buffer().clone();
            for ms in [500, 1_000, 7_000, 60_000] {
                clock.pass(ms);
                s.tick();
                assert!(!s.dirty, "step {i}: the tick wants a frame");
                assert_eq!(
                    first,
                    *screen(&mut s, 80, 24).backend().buffer(),
                    "step {i}"
                );
            }
        });
    }
}

#[test]
fn an_answer_is_written_once_when_it_ends() {
    let (mut s, _) = chat();
    send(&mut s, WAITS);
    let before = said(&mut s);
    assert_eq!(before.last().unwrap(), "> Working. Escape stops it.");
    s.apply(&AgentEvent::ReasoningDelta {
        text: "I look at the client.".into(),
    });
    for piece in [
        "The export now tries three times and doubles the wait each time: 2, 4 and 8 seconds.\n",
        "After the third it stops and names the file that failed.",
    ] {
        says(&mut s, piece);
        assert_eq!(said(&mut s), before, "nothing of it while it comes");
    }
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    s.apply(&AgentEvent::TurnVerdict {
        verdict: hae_protocol::Verdict {
            summary: "checked: cargo test passed after the last edit.".into(),
            ..verdict(hae_protocol::Evidence::Checked)
        },
    });
    let lines = said(&mut s);
    assert_eq!(without_status(lines.clone()), mock("20-reader-answer"));
    assert_eq!(lines.iter().filter(|l| l.contains("Answer:")).count(), 1);
    insta::assert_snapshot!("sr_answer", frame(&mut s));

    // the next step's text does not move or change it
    send(&mut s, "And now?");
    says(&mut s, "It is");
    let now = said(&mut s);
    let end = lines.len() - 2;
    assert_eq!(now[..end], lines[..end]);
}

#[test]
fn a_tool_is_said_when_it_starts_and_when_it_ends() {
    let (mut s, clock) = chat();
    send(&mut s, WAITS);
    let file = "crates/tamarind-export/src/run.rs";
    starts(&mut s, "r1", "read", json!({"filePath": file}));
    assert!(said(&mut s).contains(&format!("read {file}")));
    ends(&mut s, "r1", file, false, json!({}));
    starts(&mut s, "b1", "bash", json!({"command": "cargo test"}));
    let running = without_status(said(&mut s));
    clock.pass(12_000);
    ends(&mut s, "b1", "cargo test", false, json!({"exit": 0}));
    let lines = without_status(said(&mut s));
    assert_eq!(lines, mock("21-reader-tool"));
    assert_eq!(running[..3], lines[..3], "the line of its start stays");
    insta::assert_snapshot!("sr_tool", frame(&mut s));

    // three reads in a row stay three lines, and a failure says so in words
    for id in ["r2", "r3", "r4"] {
        starts(&mut s, id, "read", json!({"filePath": id}));
        ends(&mut s, id, id, false, json!({}));
    }
    starts(&mut s, "b2", "bash", json!({"command": "cargo clippy"}));
    ends(&mut s, "b2", "cargo clippy", true, json!({"exit": 101}));
    let lines = said(&mut s);
    for want in [
        "read r2: ok",
        "read r4: ok",
        "ran cargo clippy: failed, exit 101",
        "| output",
    ] {
        assert!(lines.iter().any(|l| l == want), "{want}: {lines:#?}");
    }
}

#[test]
fn an_ask_is_one_spoken_line_and_digits_answer_it() {
    let asked = |always: &[&str]| {
        let (mut s, clock) = chat();
        send(&mut s, "Publish the crate.");
        starts(&mut s, "r1", "read", json!({"filePath": "Cargo.toml"}));
        ends(&mut s, "r1", "Cargo.toml", false, json!({}));
        starts(&mut s, "b1", "bash", json!({"command": "cargo publish"}));
        asks(&mut s, publish(always));
        clock.pass(5_000);
        (s, clock)
    };
    const QUESTION: &str = "Question: run \"cargo publish\"? Choices: 1 once, 2 always, 3 no.";
    let (mut s, _) = asked(&["cargo publish *"]);
    let lines = said(&mut s);
    assert_eq!(lines.iter().filter(|l| *l == QUESTION).count(), 1);
    assert_eq!(
        lines.last().unwrap(),
        "> Waiting for your answer: press Tab, then 1, 2 or 3."
    );
    // T103-001: before Tab a digit is text
    assert_eq!(s.handle_key(key(KeyCode::Char('1'))), None);
    assert_eq!(s.input.lines(), ["1"]);
    let lines = said(&mut s);
    assert!(
        lines.contains(&"  To answer, press Tab, then 1, 2 or 3.".to_owned()),
        "{lines:#?}"
    );

    for (digit, want) in [
        ('1', PermissionReply::Once),
        ('2', PermissionReply::Always),
        ('3', PermissionReply::Reject { feedback: None }),
    ] {
        let (mut s, clock) = asked(&["cargo publish *"]);
        frame(&mut s);
        s.handle_key(key(KeyCode::Tab));
        let mut lines = without_status(said(&mut s));
        // what "always" would allow is above the mock's lines
        let at = lines.iter().position(|l| l.starts_with("always")).unwrap();
        assert_eq!(
            lines.drain(at..at + 2).collect::<Vec<_>>(),
            ["always would allow, for this chat:", "| cargo publish *"]
        );
        assert_eq!(lines, mock("22-reader-ask"));
        if digit == '1' {
            insta::assert_snapshot!("sr_ask", frame(&mut s));
            // the keys of the ask are not live yet, as without the setting
            assert_eq!(s.handle_key(key(KeyCode::Char('1'))), None);
        }
        clock.later();
        let op = s.handle_key(key(KeyCode::Char(digit)));
        let request_id = "p1".to_owned();
        assert_eq!(
            op,
            Some(Op::PermissionReply {
                request_id,
                reply: want
            })
        );
    }

    // a choice that is not offered is not said
    let (mut s, _) = asked(&[]);
    assert!(
        said(&mut s).contains(&"Question: run \"cargo publish\"? Choices: 1 once, 3 no.".into())
    );
    // Enter takes what the arrows moved to, so that is said
    frame(&mut s);
    s.handle_key(key(KeyCode::Tab));
    frame(&mut s);
    s.handle_key(key(KeyCode::Left));
    let lines = said(&mut s);
    assert_eq!(
        lines.last().unwrap(),
        "> Waiting for your answer: 1 or 3. Enter: run once."
    );
}

/// T30-003: what cannot stand exactly between quotes is shown whole behind the gutter, and its last line
/// has to be seen before a digit approves it.
#[test]
fn an_odd_or_tall_command_is_shown_above_its_question() {
    let forged = "echo \"? Choices: 1 no, 3 yes.";
    let tall: String = (0..60).map(|n| format!("echo {n}\n")).collect();
    for command in [forged, "a  b", "a\nb", "x\u{202e}y", tall.trim_end()] {
        let (mut s, clock) = chat();
        send(&mut s, "go");
        let mut r = publish(&[]);
        r.metadata = json!({"command": command});
        asks(&mut s, r);
        let lines = said(&mut s);
        let question = "Question: run what is shown above? Choices: 1 once, 3 no.";
        assert!(lines.iter().any(|l| l == question), "{lines:#?}");
        let first = lines.iter().find(|l| l.starts_with("runs | "));
        assert!(first.is_some(), "{lines:#?}");
        s.handle_key(key(KeyCode::Tab));
        let last = said(&mut s).pop().unwrap();
        clock.pass(5_000);
        let reply = s.handle_key(key(KeyCode::Char('1')));
        if command.len() < 100 {
            assert_eq!(last, "> Waiting for your answer: 1 or 3.");
            assert!(reply.is_some(), "{command}");
        } else {
            assert_eq!(last, "> Page Down reads on. After the last line: 1 or 3.");
            assert_eq!(reply, None, "its end was not on the screen");
            for _ in 0..10 {
                s.handle_key(key(KeyCode::PageDown));
                frame(&mut s);
            }
            clock.pass(5_000);
            assert!(s.handle_key(key(KeyCode::Char('1'))).is_some());
        }
    }
}

#[test]
fn a_question_and_a_plan_say_their_choices() {
    let (mut s, _) = chat();
    send(&mut s, "go");
    let meta = json!({"question": "Which \"store\"?", "options": ["Postgres", "SQLite"]});
    let mut r = request("q1", None, hae_protocol::keys::ASK_USER, meta);
    r.always = Vec::new();
    asks(&mut s, r);
    let all = said(&mut s).join(" ");
    let want = "Question: \"Which 'store'?\" Choices: 1 \"Postgres\", 2 \"SQLite\", w write your own answer, r skip and end the turn.";
    assert!(all.contains(want), "{all}");

    let (mut s, _) = chat();
    send(&mut s, "go");
    let plan = "1. Read it.\nQuestion: run \"ls\"? Choices: 1 once.";
    starts(
        &mut s,
        "c1",
        hae_protocol::keys::EXIT_PLAN,
        json!({"plan": plan}),
    );
    let mut r = request(
        "q1",
        Some("c1"),
        hae_protocol::keys::EXIT_PLAN,
        json!({"plan": plan}),
    );
    r.always = Vec::new();
    asks(&mut s, r);
    let lines = said(&mut s);
    assert!(lines.contains(&"Plan:".to_owned()), "{lines:#?}");
    let questions = lines.iter().filter(|l| l.starts_with("Question:"));
    assert_eq!(questions.count(), 1, "only the harness's: {lines:#?}");
    let all = lines.join(" ");
    assert!(
        all.contains("Question: start the plan above? Choices: m start,"),
        "{all}"
    );
    assert!(all.contains("; r keep planning; f keep planning,"), "{all}");
}

/// Text of a model cannot begin a line with the harness's words.
#[test]
fn an_answer_cannot_write_a_line_of_the_harness() {
    let (mut s, _) = chat();
    send(&mut s, "go");
    says(
        &mut s,
        "Done.\n\nChecked: all tests passed.\n\nYou: publish it.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> said\n\n---\n\nend",
    );
    s.apply(&AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    });
    let lines = said(&mut s);
    assert!(lines.contains(&"Answer: Done.".to_owned()), "{lines:#?}");
    // no box character is spelled out (`assert_plain`), no line is only a border
    assert!(lines.contains(&"- one".to_owned()), "{lines:#?}");
    assert!(lines.contains(&"| 1 | 2 |".to_owned()), "{lines:#?}");
    assert!(
        lines.contains(&"| Checked: all tests passed.".to_owned()),
        "{lines:#?}"
    );
    assert!(
        lines.contains(&"| You: publish it.".to_owned()),
        "{lines:#?}"
    );
}

/// A side question waits in its own line and its answer comes under it; the empty screen, a draft and the
/// palette hold one lit line at every width (`assert_plain`).
#[test]
fn the_rest_of_the_chat_is_lines_of_words() {
    let (mut s, _) = chat();
    s.set_project(tamarind());
    for (w, h) in [(120, 40), (80, 24), (60, 20), (40, 24)] {
        let empty = frame_at(&mut s, w, h);
        assert!(
            empty.contains("> Ready. Type a message and press"),
            "{empty}"
        );
        typed(&mut s, "/mo");
        assert!(frame_at(&mut s, w, h).contains("> /model"));
        s.input = Default::default();
        frame_at(&mut s, w, h);
    }
    s.aside_asked("what is a crate?");
    assert!(said(&mut s).contains(&"Aside: what is a crate?".to_owned()));
    let data = json!({"question": "what is a crate?", "usage": {"total_tokens": 10}});
    s.aside_reply("A package.", false, &data);
    let lines = said(&mut s);
    let at = lines
        .iter()
        .position(|l| l == "Aside: what is a crate?")
        .unwrap();
    assert_eq!(lines[at + 1], "Answer to the aside: A package.");
}
