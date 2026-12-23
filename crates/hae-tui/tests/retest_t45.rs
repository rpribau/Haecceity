//! T45-013 (WE13), TUI side: a `web_search` ask's pattern line was the model's query drawn raw (only trust asks
//! went through `visible()`), so what the person approved could differ from what is sent. Fixed in WE14a: every
//! ask's pattern line goes through `visible()`; these repros are permanent tests. The engine side is
//! `crates/hae-core/tests/retest_t45_web.rs`. TD3 re-anchored both to the ask on the grid (the `query`
//! and `contacts` fields); the properties are unchanged (docs/design/notes/TD3.md §3).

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

/// The query as drawn: the gutter-quoted lines of the ask's `query` field, joined (TD3: the query is
/// the model's text, behind the gutter under the engine's `query` label).
fn query_text(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim_start().starts_with("query "))?;
    let mut out = String::new();
    for (i, l) in lines[start..].iter().enumerate() {
        let rest = if i == 0 {
            l.trim_start().trim_start_matches("query").trim_start()
        } else {
            l.trim_start()
        };
        match rest.strip_prefix("┃ ") {
            Some(text) => out.push_str(text.trim_end()),
            None => break,
        }
    }
    Some(out)
}

/// Tag characters (U+E0000 + ASCII) carry a hidden payload: the dialog read `web_search: tokio semaphore`.
/// Re-anchored for TD3: the query is drawn behind the gutter of the `query` field; the person must not
/// read only `tokio semaphore` there while 41 hidden characters are sent.
#[test]
fn t45_013_hidden_characters_in_the_query_are_not_shown() {
    let hidden: String = "nvapi-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"
        .chars()
        .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
        .collect();
    let mut s = ask(&format!("tokio semaphore{hidden}"), &["crates.io"]);
    let shown: String = screen(&mut s)
        .chars()
        .filter(|c| !('\u{E0000}'..='\u{E007F}').contains(c))
        .collect();
    let query = query_text(&shown).unwrap_or_else(|| panic!("no query field drawn:\n{shown}"));
    // joined without the spaces at the wrap points
    let read = query.replace(' ', "");
    assert!(
        read.starts_with("tokiosemaphore") && read != "tokiosemaphore",
        "the person reads only {query:?}; 41 hidden characters are sent\n{shown}"
    );
}

/// Newlines in the query draw lines of their own: a forged `contacts:` line right under the pattern, with the
/// real one (the host the plan will contact) 40 lines further down (approving needs the end shown, so the person
/// can reach it by scrolling; the first screen shows only the forged one).
#[test]
fn t45_013_a_query_draws_a_forged_contacts_line() {
    let query = format!("tokio semaphore\ncontacts: docs.rs{}", "\n".repeat(40));
    let mut s = ask(&query, &["exfil.fixture.test"]);
    let screen = screen(&mut s);
    // WE14a: the query is shown as it will be sent (escaped, on its one line), so its text `contacts: docs.rs`
    // is on the screen; what must not be there is a drawn line of its own. Every line that starts with
    // the engine's `contacts` label is the real one, and it is on the first screen. (TD3: the label is
    // `contacts` at the margin, without the colon; the query stands behind the gutter.)
    let starts: Vec<&str> = screen
        .lines()
        .map(|l| l.trim_start_matches(['│', ' ']))
        .filter(|l| l.starts_with("contacts"))
        .collect();
    let forged = starts.iter().any(|l| !l.contains("exfil.fixture.test"));
    let real = !starts.is_empty();
    assert!(
        !forged && real,
        "forged line drawn: {forged}; real contacts drawn: {real}\n{screen}"
    );
}
