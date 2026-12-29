//! 0.3.2 MP1 (docs/design/V0.3.2-PART-B.md §5.2): `/server:prompt` in the terminal: its rows, the ask
//! before the text is sent (`docs/design/tui-mock/partb-19-prompt-ask-*`) and the message's row after.

use std::time::Duration;

use hae_protocol::{McpPrompt, McpPromptArg};
use serde_json::json;

use super::*;

const TEXT: &str = "<mcp_prompt server=\"linear\" name=\"triage\" role=\"user\">\nRead issue ABC-12.\n</mcp_prompt>";

fn offered(status: McpStatus) -> AppState {
    let mut s = state();
    s.set_commands(vec![command("linear:mine", "My own", false, false)]);
    s.apply(&AgentEvent::McpStatusChanged {
        server: "linear".into(),
        status,
    });
    let prompt = |name: &str, args: &[&str]| McpPrompt {
        name: name.into(),
        summary: format!("what {name} does"),
        args: (args.iter())
            .map(|a| McpPromptArg {
                name: (*a).into(),
                required: true,
            })
            .collect(),
    };
    s.apply(&AgentEvent::McpOffers {
        server: "linear".into(),
        prompts: vec![
            prompt("triage", &["issue"]),
            prompt("standup", &[]),
            prompt("mine", &[]),
        ],
        resources: 0,
    });
    s
}

fn connected() -> AppState {
    offered(McpStatus::Connected { tool_count: 3 })
}

fn screen(s: &mut AppState) -> String {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| s.render(f)).unwrap();
    let b = t.backend().buffer();
    (0..24u16)
        .map(|y| (0..80u16).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n")
        .collect()
}

fn typed(s: &mut AppState, text: &str) {
    for c in text.chars() {
        s.handle_key(key(KeyCode::Char(c)));
    }
}

/// `/linear:triage ABC-12` sent and its ask open, with the ask's keys.
fn asked() -> AppState {
    let mut s = connected();
    typed(&mut s, "/linear:triage ABC-12");
    assert_eq!(
        s.handle_key(key(KeyCode::Enter)),
        Some(Op::RunCommand {
            name: "linear:triage".into(),
            arguments: "ABC-12".into(),
            attachments: Vec::new(),
        })
    );
    s.apply(&AgentEvent::PermissionRequested {
        request: PermissionRequest {
            id: "p1".into(),
            session_id: "ses_1".into(),
            tool_call_id: None,
            permission: "server-prompt".into(),
            patterns: vec!["linear:triage".into()],
            always: Vec::new(),
            metadata: json!({"server": "linear", "prompt": "triage", "typed": "/linear:triage ABC-12", "text": TEXT}),
            child: None,
        },
    });
    s.handle_key(key(KeyCode::Tab));
    s
}

fn answered(s: &mut AppState, c: char) -> PermissionReply {
    std::thread::sleep(Duration::from_millis(800));
    let Some(Op::PermissionReply { request_id, reply }) = s.handle_key(key(KeyCode::Char(c)))
    else {
        panic!("{c} did not answer");
    };
    s.apply(&AgentEvent::PermissionResolved {
        request_id,
        reply: reply.clone(),
    });
    reply
}

#[test]
fn a_connected_servers_prompts_are_rows_with_its_name() {
    let mut s = connected();
    typed(&mut s, "/linear:");
    let rows: Vec<String> = s.slash_rows().iter().map(|r| r.name.clone()).collect();
    assert_eq!(rows, ["linear:mine", "linear:standup", "linear:triage"]);
    let shown = screen(&mut s);
    let row = |name: &str| shown.lines().find(|l| l.contains(name)).unwrap().trim_end();
    assert!(row("/linear:mine").ends_with("yours"), "{shown}");
    assert!(row("/linear:triage …").ends_with("linear"), "{shown}");
    // Nothing of a server that is not connected, whatever it offered before.
    let mut s = offered(McpStatus::Disabled);
    typed(&mut s, "/linear:");
    assert_eq!(s.slash_rows().len(), 1);
}

#[test]
fn the_ask_shows_the_text_and_has_two_answers() {
    let mut s = asked();
    let shown = screen(&mut s);
    for word in [
        "? send     this as your message?",
        "The server linear wrote it, not you.",
        "┃ Read issue ABC-12.",
        "s send   c cancel",
    ] {
        assert!(shown.contains(word), "{word}\n{shown}");
    }
    assert!(!shown.contains("always"), "{shown}");
    std::thread::sleep(Duration::from_millis(800));
    for c in "oarfyn1234S".chars() {
        assert_eq!(s.handle_key(key(KeyCode::Char(c))), None, "{c}");
    }
}

#[test]
fn a_sent_prompt_says_whose_text_it_is_and_opens_to_it() {
    let mut s = asked();
    screen(&mut s);
    assert_eq!(answered(&mut s, 's'), PermissionReply::Once);
    s.apply(&AgentEvent::TurnStarted);
    let opens = |s: &mut AppState| {
        s.show_thinking = true;
        s.toggle_display_thinking();
        let folded = screen(s);
        assert!(folded.contains("/linear:triage ABC-12"), "{folded}");
        assert!(
            folded.contains("from the server \"linear\" · 3 lines"),
            "{folded}"
        );
        assert!(!folded.contains("Read issue"), "{folded}");
        s.toggle_display_thinking();
        let open = screen(s);
        assert!(open.contains("┃ Read issue ABC-12."), "{open}");
    };
    opens(&mut s);
    // The same after the chat is opened again.
    let mut s = state();
    s.restore(&[Message::user(format!("/linear:triage ABC-12\n\n{TEXT}"))]);
    opens(&mut s);
}

#[test]
fn a_cancelled_prompt_gives_the_line_back() {
    let mut s = asked();
    screen(&mut s);
    assert!(matches!(
        answered(&mut s, 'c'),
        PermissionReply::Reject { feedback: None }
    ));
    assert_eq!(s.input.lines(), ["/linear:triage ABC-12"]);
    assert!(!s.entries.iter().any(|e| matches!(e.block, Block::User(_))));
    assert!(screen(&mut s).contains("Nothing was sent."));
}

/// 0.3.2 MP2 (V0.3.2-PART-B.md §5.3): `@server:` lists what the server can give; one chosen goes with
/// the message.
#[test]
fn a_servers_files_are_listed_and_attached() {
    use hae_protocol::commands::ReplyFormat;
    use hae_protocol::{AttachKind, AttachRef, Attached};
    let reply = |s: &mut AppState, data: serde_json::Value| {
        s.apply(&AgentEvent::CommandReply {
            name: "mcp".into(),
            format: ReplyFormat::Plain,
            text: "said".into(),
            is_error: false,
            data,
        });
    };
    let asked = |s: &mut AppState| match s.due_op() {
        Some(Op::Command { name, args }) => format!("{name} {args}"),
        other => panic!("{other:?}"),
    };
    let mut s = connected();
    typed(&mut s, "fixed? @linear:abc");
    assert_eq!(asked(&mut s), "mcp resources linear abc");
    reply(
        &mut s,
        json!({"state": "loading", "total": 0, "resources": []}),
    );
    assert!(screen(&mut s).contains("Asking the server linear for its files"));
    // The engine still asked the server: the question comes again.
    let later = (s.clock)() + Duration::from_secs(1);
    s.clock = Box::new(move || later);
    assert_eq!(asked(&mut s), "mcp resources linear abc");
    reply(
        &mut s,
        json!({"state": "ready", "total": 3, "matches": 2, "resources": [
            {"name": "ABC-12: Export stops", "uri": "linear://issue/ABC-12", "bytes": 3120, "kind": "text"},
            {"name": "ABC-9 \u{202e}shot", "uri": "linear://issue/ABC-9", "kind": "image"},
        ]}),
    );
    let drawn = screen(&mut s);
    assert!(drawn.contains("ABC-12: Export stops") && drawn.contains("linear://issue/ABC-12"));
    assert!(
        drawn.contains("\\u{202e}") && !drawn.contains('\u{202e}'),
        "{drawn}"
    );
    s.handle_key(key(KeyCode::Enter));
    let drawn = screen(&mut s);
    assert!(
        drawn.contains("attached") && drawn.contains("3 KB"),
        "{drawn}"
    );
    assert!(
        drawn.contains("fixed? ") && !drawn.contains("@linear"),
        "{drawn}"
    );
    let Some(Op::UserInput { attachments, .. }) = s.handle_key(key(KeyCode::Enter)) else {
        panic!("not sent");
    };
    let url = "mcp:linear:linear://issue/ABC-12".to_owned();
    assert_eq!(attachments, [AttachRef::Url { url: url.clone() }]);
    s.apply(&AgentEvent::Attached {
        attachments: vec![Attached {
            kind: AttachKind::File,
            name: "ABC-12: Export stops".into(),
            path: None,
            url: Some(url),
            bytes: 3120,
            picture: None,
            refused: None,
            note: None,
        }],
    });
    let drawn = screen(&mut s);
    assert!(
        drawn.contains("ABC-12: Export stops") && drawn.contains("from linear"),
        "{drawn}"
    );
    // A typed `/mcp resources` is answered in the transcript.
    reply(&mut s, json!({"state": "ready", "resources": []}));
    assert!(screen(&mut s).contains("said"));
}
