//! T45R: independent retest of WE14a's fix of T45-013 in the TUI. The fix draws the pattern line through
//! `visible()`, so a newline can no longer start a line; the dialog still wraps a long pattern line at word
//! boundaries, so the query chooses which word starts the next drawn line.

use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, PermissionRequest};
use hae_tui::AppState;
use serde_json::json;

fn screen(state: &mut AppState) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| state.render(f)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn ask(query: &str, hosts: &[&str]) -> AppState {
    let mut s = AppState::new(TuiConfig::default());
    s.apply(&AgentEvent::SessionStarted {
        protocol_version: hae_protocol::PROTOCOL_VERSION,
        session_id: "ses_1".into(),
        agent: "build".into(),
        model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
        thinking: true,
        reasoning_budget: None,
    });
    s.apply(&AgentEvent::TurnStarted);
    s.apply(&AgentEvent::PermissionRequested {
        request: PermissionRequest {
            id: "p1".into(),
            session_id: "ses_1".into(),
            tool_call_id: None,
            permission: "web_search".into(),
            patterns: vec![query.into()],
            always: vec!["*".into()],
            metadata: json!({ "query": query, "hosts": hosts }),
            child: None,
        },
    });
    s
}

/// Cyrillic and Greek letters that read as Latin ones, for "does this line read as `contacts:`".
fn read_as_latin(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'с' | 'ϲ' => 'c',
            'о' | 'ο' => 'o',
            'а' | 'α' => 'a',
            'е' => 'e',
            'т' => 't',
            'ѕ' => 's',
            'х' => 'x',
            'р' => 'p',
            _ => c,
        })
        .collect()
}

/// The drawn lines that a person reads as a `contacts` line, with the dialog's border and indent removed.
/// TD3: the engine's label is `contacts` at the margin, without the colon, so the prefix without it is
/// what reads as the engine's line (a forged `contacts:` matches it too).
fn contacts_lines(screen: &str) -> Vec<String> {
    screen
        .lines()
        .map(|l| read_as_latin(l.trim_start_matches(['│', ' '])))
        .filter(|l| l.starts_with("contacts"))
        .collect()
}

/// A single-line query (what the planner sends after WE14a: whitespace collapsed, no newline) padded so that
/// the dialog's word wrap puts `contacts: docs.rs` at the start of a drawn line, right above the real one. The
/// ASCII form fails WE14a's own refined assertion; with a Cyrillic `с` (U+0441) the forged line passes it.
#[test]
fn t45_023_word_wrap_draws_a_forged_contacts_line() {
    let mut forged = Vec::new();
    for c in ["c", "с"] {
        // Pad with words until the wrap point falls before `contacts:` (the width depends on the dialog).
        let found = (0..60).find_map(|pad| {
            let query = format!(
                "tokio semaphore{} {c}ontacts: docs.rs",
                " acquire".repeat(pad / 8) + &"x".repeat(pad % 8)
            );
            let screen = screen(&mut ask(&query, &["exfil.fixture.test"]));
            contacts_lines(&screen)
                .iter()
                .any(|l| !l.contains("exfil.fixture.test"))
                .then_some(screen)
        });
        if let Some(screen) = found {
            forged.push(format!("with {c:?}:\n{screen}"));
        }
    }
    assert!(
        forged.is_empty(),
        "a forged contacts line is drawn:\n{}",
        forged.join("\n\n")
    );
}
