//! FR3: the set-up's steps, keys and frames. The fixture is the approved mock's
//! (`examples/setup_mock/steps.rs`, `docs/design/tui-mock/setup-*`): the frames of the states the
//! product draws the same way are compared with the mock's files line for line.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_protocol::wire::{
    LocalServer, Reading, ReadingPhase, SetupCheck, SetupCheckLevel, SetupCli, SetupErrorKind,
    SetupKeySource, SetupKeyState, SetupModelsResult, SetupProvider,
};

use super::*;
use crate::theme::{Depth, Look, Motion, Theme};

/// 2026-12-21, noon UTC: the mock's "21 Dec".
const NOW: u64 = 1_797_854_400;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Accepted,
    Unproved,
    Fails(SetupErrorKind),
}

#[derive(Clone)]
struct Fx {
    env_key: bool,
    saved_key: bool,
    claude: bool,
    answer: Answer,
    local: bool,
    read: Reading,
    check_fails: bool,
    config_is_link: bool,
}

const FILES: Reading = Reading {
    phase: ReadingPhase::Files,
    done: 412,
    total: 1003,
};

fn fx() -> Fx {
    Fx {
        env_key: false,
        saved_key: false,
        claude: false,
        answer: Answer::Accepted,
        local: true,
        read: FILES,
        check_fails: false,
        config_is_link: false,
    }
}

fn ready() -> Fx {
    Fx {
        env_key: true,
        saved_key: true,
        claude: true,
        read: Reading {
            phase: ReadingPhase::History,
            done: 0,
            total: 0,
        },
        ..fx()
    }
}

/// What the actions saw: the keys saved (for the planted-key test), the models, the checks.
#[derive(Default)]
struct Seen {
    keys: Vec<(String, String)>,
    models: Vec<String>,
    removed: Vec<String>,
    checks: Vec<(String, bool)>,
    local: usize,
}

fn row(id: &str, label: &str, var: Option<&str>, host: &str, made: Option<&str>) -> SetupProvider {
    SetupProvider {
        id: id.into(),
        label: label.into(),
        key_vars: var.map(|v| vec![v.to_owned()]).unwrap_or_default(),
        key: if var.is_some() {
            SetupKeyState::NotSet
        } else {
            SetupKeyState::NotNeeded
        },
        local: var.is_none() && id != CLAUDE,
        main: id == "nvidia",
        key_source: None,
        saved_at_ms: None,
        cli: None,
        experimental: None,
        where_key: made.map(str::to_owned),
        host: Some(host.to_owned()),
        host_note: None,
    }
}

fn providers(f: &Fx) -> Vec<SetupProvider> {
    let mut v = vec![
        row(
            "nvidia",
            "NVIDIA",
            Some("NVIDIA_API_KEY"),
            "https://integrate.api.nvidia.com",
            Some("Keys are made at build.nvidia.com, under API keys."),
        ),
        row(
            "openai",
            "OpenAI",
            Some("OPENAI_API_KEY"),
            "https://api.openai.com",
            Some("Keys are made at platform.openai.com, under API keys."),
        ),
        row(
            "anthropic",
            "Anthropic",
            Some("ANTHROPIC_API_KEY"),
            "https://api.anthropic.com",
            Some("Keys are made at console.anthropic.com, under API keys."),
        ),
        row(
            "openrouter",
            "OpenRouter",
            Some("OPENROUTER_API_KEY"),
            "https://openrouter.ai",
            Some("Keys are made at openrouter.ai, under Keys."),
        ),
        row("ollama", "Ollama", None, "http://localhost:11434", None),
        row("lmstudio", "LM Studio", None, "http://localhost:1234", None),
        row("vllm", "vLLM", None, "http://localhost:8000", None),
        row("llamacpp", "llama.cpp", None, "http://localhost:8080", None),
        row(
            CLAUDE,
            "Claude plan, through the Claude Code CLI",
            None,
            "",
            None,
        ),
    ];
    let claude = v.last_mut().unwrap();
    claude.host = None;
    claude.cli = Some(if f.claude {
        SetupCli::Found
    } else {
        SetupCli::NotFound
    });
    claude.experimental = Some(true);
    if f.env_key {
        v[0].key = SetupKeyState::Set;
        v[0].key_source = Some(SetupKeySource::Env);
    }
    if f.saved_key {
        v[3].key = SetupKeyState::Set;
        v[3].key_source = Some(SetupKeySource::File);
        v[3].saved_at_ms = Some(NOW * 1000);
    }
    v
}

fn models_of(provider: &str) -> (Vec<String>, u32) {
    let (list, measured): (&[&str], u32) = match provider {
        "nvidia" => (
            &[
                "nemotron-3-nano-30b-a3b",
                "nemotron-3-super-120b-a12b",
                "nemotron-3-ultra-550b-a55b",
                "deepseek-ai/deepseek-v3.2",
                "moonshotai/kimi-k2-instruct",
                "qwen/qwen3-coder-480b-a35b",
            ],
            3,
        ),
        "openai" => (&["gpt-4.1", "gpt-5", "gpt-5-mini", "gpt-5-nano"], 0),
        _ => (&[], 0),
    };
    (list.iter().map(|m| (*m).to_owned()).collect(), measured)
}

fn said(kind: SetupErrorKind) -> String {
    let host = "api.openai.com";
    match kind {
        SetupErrorKind::WrongKey => format!(
            "{host} refused this key (401).\nIncorrect API key provided: [key]. You can find your API key in your account settings."
        ),
        SetupErrorKind::NoCredit => format!(
            "{host}: the key is accepted but the account cannot pay for requests (402).\ninsufficient_quota: You exceeded your current quota."
        ),
        SetupErrorKind::Proxy => {
            "your proxy refused the request (407); the request went through your proxy proxy.example.org:3128.".into()
        }
        _ => format!("{host} could not be reached: no network."),
    }
}

fn setup_with(f: &Fx, seen: Arc<Mutex<Seen>>) -> Setup {
    let read = f.read;
    let answer = f.answer;
    let local = f.local;
    let link = f.config_is_link;
    let (s1, s2, s3, s4, s5) = (
        seen.clone(),
        seen.clone(),
        seen.clone(),
        seen.clone(),
        seen.clone(),
    );
    Setup {
        project: "tamarind".into(),
        providers: providers(f),
        model: ("nvidia".into(), "nemotron-3-ultra-550b-a55b".into()),
        key_file: "~/.local/share/hae/model-keys/keys.json".into(),
        config_file: "~/.config/hae/hae.jsonc".into(),
        knowledge: true,
        again: false,
        checks: if f.check_fails {
            vec![SetupCheck {
                level: SetupCheckLevel::Fail,
                what: "MCP server files".into(),
                detail: "npx was not found on PATH".into(),
                fix: Some("hae doctor says how to fix it.".into()),
            }]
        } else {
            vec![]
        },
        now: NOW,
        reading: Box::new(move || read),
        local: Arc::new(move || {
            s5.lock().unwrap().local += 1;
            if local {
                vec![LocalServer {
                    provider: "ollama".into(),
                    base_url: "http://localhost:11434/v1".into(),
                    models: vec![
                        "llama3.2:3b".into(),
                        "nemotron-mini:4b".into(),
                        "qwen3-coder:30b".into(),
                    ],
                }]
            } else {
                vec![]
            }
        }),
        check: Arc::new(move |id: &str, key: Option<&Secret>| {
            s1.lock()
                .unwrap()
                .checks
                .push((id.to_owned(), key.is_some()));
            let (models, measured) = models_of(id);
            match answer {
                Answer::Fails(kind) => SetupModelsResult {
                    models: vec![],
                    error: Some(said(kind)),
                    measured: None,
                    key_verified: None,
                    error_kind: Some(kind),
                },
                a => SetupModelsResult {
                    models,
                    error: None,
                    measured: Some(measured),
                    key_verified: key.map(|_| a == Answer::Accepted),
                    error_kind: None,
                },
            }
        }),
        save_key: Box::new(move |id: &str, key: &Secret| {
            s2.lock()
                .unwrap()
                .keys
                .push((id.to_owned(), key.expose().to_owned()));
            Ok(())
        }),
        remove_key: Box::new(move |id: &str| {
            s3.lock().unwrap().removed.push(id.to_owned());
            Ok(())
        }),
        save_model: Box::new(move |m: &str| {
            if link {
                return Err(
                    "~/.config/hae/hae.jsonc is a link; hae writes only a plain file. \
                            Put \"model\" in the file it points to."
                        .into(),
                );
            }
            s4.lock().unwrap().models.push(m.to_owned());
            Ok(())
        }),
        builtin_models: Box::new(|id: &str| {
            let (v, n) = models_of(id);
            (v, n as usize)
        }),
    }
}

/// The screen and a clock: each key comes a second after the last (no burst, no quiet window).
struct H {
    s: Screen,
    now: Instant,
    seen: Arc<Mutex<Seen>>,
}

impl H {
    fn new(f: Fx) -> H {
        let seen = Arc::new(Mutex::new(Seen::default()));
        H {
            s: Screen::new(setup_with(&f, seen.clone())),
            now: Instant::now(),
            seen,
        }
    }

    fn press(&mut self, code: KeyCode) -> Option<End> {
        self.now += Duration::from_secs(1);
        self.s
            .key(KeyEvent::new(code, KeyModifiers::NONE), self.now)
    }

    fn keys(mut self, codes: &[KeyCode]) -> H {
        for c in codes {
            self.press(*c);
            self.s.poll(true);
        }
        self
    }

    fn paste(mut self, text: &str) -> H {
        self.now += Duration::from_secs(1);
        self.s.paste(text, self.now);
        self
    }

    fn settle(mut self) -> H {
        self.s.poll(true);
        self
    }

    fn frame(&mut self, w: u16, h: u16, ascii: bool) -> String {
        let look = Look {
            theme: Theme::Dark,
            depth: Depth::None,
            ascii,
            motion: Motion::Reduced,
            reader: false,
        };
        crate::theme::with_look(look, || {
            let lines = self.s.lines(w, h);
            assert_eq!(lines.len(), usize::from(h), "{w}x{h}");
            let mut out = String::new();
            for l in &lines {
                let t: String = l.spans.iter().map(|s| s.content.as_ref()).collect();
                assert!(
                    unicode_width::UnicodeWidthStr::width(t.as_str()) <= usize::from(w),
                    "{w}x{h}: {t:?}"
                );
                out.push_str(t.trim_end());
                out.push('\n');
            }
            out
        })
    }
}

use KeyCode::{Char, Down, Enter, Esc};

fn x41() -> String {
    "x".repeat(41)
}

/// OpenAI (row 2 when nothing is ready), a key pasted, Enter: the question.
fn openai(f: Fx, key: &str) -> H {
    H::new(f).keys(&[Char('2')]).paste(key).keys(&[Enter])
}

fn checked(f: Fx) -> H {
    openai(f, &x41()).keys(&[Enter]).settle()
}

fn fails(kind: SetupErrorKind) -> Fx {
    Fx {
        answer: Answer::Fails(kind),
        ..fx()
    }
}

/// The states of the mock this screen draws the same way, by the mock's number and name.
fn states() -> Vec<(&'static str, H)> {
    let other = format!("{}{}", "sk-ant-", "x".repeat(34));
    vec![
        ("01-first", H::new(fx())),
        ("02-ready", H::new(ready())),
        (
            "03-first-check",
            H::new(Fx {
                read: Reading {
                    phase: ReadingPhase::Sessions,
                    done: 12,
                    total: 38,
                },
                check_fails: true,
                ..fx()
            }),
        ),
        ("04-look", H::new(fx()).keys(&[Char('5')])),
        ("05-local", H::new(fx()).keys(&[Char('5'), Enter])),
        (
            "06-local-none",
            H::new(Fx {
                local: false,
                ..fx()
            })
            .keys(&[Char('5'), Enter]),
        ),
        ("07-key", H::new(fx()).keys(&[Char('2')])),
        (
            "08-key-pasted",
            H::new(fx()).keys(&[Char('2')]).paste(&x41()),
        ),
        (
            "09-key-line-break",
            H::new(fx()).keys(&[Char('2')]).paste("xxxxxxxx\nxxxxxxxx"),
        ),
        ("10-question", openai(fx(), &x41())),
        ("11-question-other", openai(fx(), &other)),
        ("13-wrong-key", checked(fails(SetupErrorKind::WrongKey))),
        ("14-no-credit", checked(fails(SetupErrorKind::NoCredit))),
        ("15-no-network", checked(fails(SetupErrorKind::NoNetwork))),
        ("16-proxy", checked(fails(SetupErrorKind::Proxy))),
        (
            "17-unproved",
            checked(Fx {
                answer: Answer::Unproved,
                ..fx()
            }),
        ),
        ("18-models", checked(fx())),
        ("19-models-measured", H::new(ready()).keys(&[Enter, Enter])),
        (
            "21-models-typed",
            H::new(ready()).keys(&[
                Enter,
                Enter,
                Char('n'),
                Char('e'),
                Char('m'),
                Char('o'),
                Char('t'),
                Char('r'),
                Char('o'),
                Char('n'),
                Char('-'),
                Char('3'),
                Char('.'),
                Char('5'),
                Char('-'),
                Char('b'),
                Char('o'),
                Char('l'),
                Char('t'),
            ]),
        ),
    ]
}

fn mock_frame(name: &str, w: u16, h: u16, ascii: bool) -> Option<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/tui-mock"); // public-tree: optional
    let suffix = if ascii { "-ascii" } else { "" };
    std::fs::read_to_string(format!("{dir}/setup-{name}-{w}x{h}{suffix}.txt")).ok()
}

/// The product draws these states as the approved mock does, at its four sizes, in Unicode and
/// in ASCII (a text frame has no colour: the `NO_COLOR` frame is the plain one).
#[test]
fn the_frames_match_the_approved_mock() {
    let mut compared = 0;
    for (name, mut h) in states() {
        for (w, ht) in [(120, 40), (80, 24), (60, 20), (40, 24)] {
            for ascii in [false, true] {
                let Some(mock) = mock_frame(name, w, ht, ascii) else {
                    continue;
                };
                assert_eq!(
                    h.frame(w, ht, ascii),
                    mock,
                    "{name} at {w}x{ht} ascii={ascii}"
                );
                compared += 1;
            }
        }
    }
    if mock_frame("01-first", 80, 24, false).is_none() {
        eprintln!("skipped: docs/design/tui-mock is not in this tree");
        return;
    }
    assert_eq!(compared, states().len() * 8, "every state at every size");
}

/// Every state, every size, both glyph sets: exactly one lit cell, no Unicode in ASCII, the
/// frame's size; TD7's plain look holds (no hue) at 60 columns.
#[test]
fn every_state_has_one_lit_cell_and_reads_in_plain_ascii() {
    let mut all = states();
    all.push(("checking", openai(fx(), &x41()).keys(&[Enter])));
    all.push(("claude", H::new(fx()).keys(&[Char('6')])));
    all.push((
        "not-saved",
        H::new(Fx {
            config_is_link: true,
            ..ready()
        })
        .keys(&[Enter, Enter, Enter]),
    ));
    for (name, mut h) in all {
        for (w, ht) in [(120, 40), (80, 24), (60, 20), (40, 24), (200, 60)] {
            let text = h.frame(w, ht, false);
            assert_eq!(text.matches('▌').count(), 1, "{name} {w}x{ht}:\n{text}");
            let text = h.frame(w, ht, true);
            assert!(text.is_ascii(), "{name} {w}x{ht}:\n{text}");
        }
        let frame = crate::theme::with_look(crate::theme::PLAIN, || {
            let area = ratatui::layout::Rect::new(0, 0, 60, 20);
            let mut buf = ratatui::buffer::Buffer::empty(area);
            ratatui::widgets::Widget::render(Paragraph::new(h.s.lines(60, 20)), area, &mut buf);
            crate::theme::assert_plain(&buf)
        });
        if name == "01-first" {
            insta::assert_snapshot!("td7_first_run_60", frame);
        }
    }
}

#[test]
fn the_list_starts_on_a_ready_provider_and_never_on_the_claude_plan() {
    // nothing ready: NVIDIA
    let h = H::new(fx());
    assert_eq!(h.s.rows()[h.s.sel].id, "nvidia");
    // ready first; the main model's provider when it is ready
    let h = H::new(ready());
    let rows = h.s.rows();
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()[..3],
        ["nvidia", "openrouter", CLAUDE]
    );
    assert_eq!(rows[h.s.sel].id, "nvidia");
    // the main provider not ready: the first ready row that takes a key
    let h = H::new(Fx {
        env_key: false,
        ..ready()
    });
    assert_eq!(h.s.rows()[h.s.sel].id, "openrouter");
    // the Claude plan the only ready one, even as the main model's provider: never lit first
    let mut f = Fx {
        claude: true,
        ..fx()
    };
    f.read = FILES;
    let mut h = H::new(f);
    for p in &mut h.s.setup.providers {
        p.main = p.id == CLAUDE;
    }
    h.s.sel = h.s.start();
    let rows = h.s.rows();
    assert_eq!(rows[0].id, CLAUDE, "ready first");
    assert_eq!(rows[h.s.sel].id, "nvidia");
    // its row is last among the not-ready, and says only "experimental"
    let mut h = H::new(fx());
    let text = h.frame(80, 24, false);
    let line = text.lines().find(|l| l.contains("Claude plan")).unwrap();
    assert!(line.contains("Claude plan · experimental"), "{line}");
    assert_eq!(h.s.rows().last().unwrap().id, CLAUDE);
}

#[test]
fn keys_filter_choose_and_go_back_one_step_at_a_time() {
    let mut h = H::new(fx());
    for c in "anth".chars() {
        h.press(Char(c));
    }
    assert_eq!(h.s.rows().len(), 1);
    assert_eq!(h.press(Char('9')), None, "a digit types once filtering");
    assert!(h.s.rows().is_empty());
    assert_eq!(h.press(Enter), None, "nothing matches");
    h.press(KeyCode::Backspace);
    // Esc clears a filter before it goes back
    h.press(Esc);
    assert!(h.s.filter.is_empty());
    h.press(Char('3'));
    assert_eq!(h.s.step, Step::Key("anthropic".into()));
    // Esc at each depth: key → list; question → key (the key kept); checking → question
    let mut h = openai(fx(), &x41());
    assert_eq!(h.s.step, Step::Question("openai".into()));
    h.press(Esc);
    assert_eq!(h.s.step, Step::Key("openai".into()));
    assert_eq!(
        h.s.field.label(),
        "41 characters",
        "the key is back in the field"
    );
    h.press(Enter);
    h.press(Enter);
    assert_eq!(h.s.step, Step::Checking("openai".into()));
    h.press(Esc);
    assert_eq!(h.s.step, Step::Question("openai".into()));
    h.press(Esc);
    h.press(Esc);
    assert_eq!(h.s.step, Step::Ways);
    assert!(h.s.typed.is_none() && h.s.field.is_empty());
    assert_eq!(h.press(Esc), Some(End::Left));
    assert!(h.seen.lock().unwrap().keys.is_empty(), "nothing saved");
    // Ctrl+C leaves from anywhere but the field (there it cancels the field)
    let mut h = H::new(fx()).keys(&[Char('5')]);
    let ctrl_c = KeyEvent::new(Char('c'), KeyModifiers::CONTROL);
    assert_eq!(h.s.key(ctrl_c, h.now), Some(End::Left));
}

#[test]
fn a_key_checked_and_a_model_chosen_saves_both() {
    let mut h = checked(fx());
    let seen = h.seen.clone();
    assert_eq!(seen.lock().unwrap().checks, [("openai".to_owned(), true)]);
    assert_eq!(
        seen.lock().unwrap().keys.len(),
        1,
        "saved after the check passed"
    );
    h.press(Down);
    assert_eq!(h.press(Enter), Some(End::Started("openai/gpt-5".into())));
    assert_eq!(seen.lock().unwrap().models, ["openai/gpt-5"]);
    // any id typed is taken
    let mut h = H::new(ready()).keys(&[Enter, Enter, Char('m'), Char('y')]);
    assert_eq!(h.press(Enter), Some(End::Started("nvidia/my".into())));
}

#[test]
fn a_refused_key_writes_nothing_and_cannot_be_saved_anyway() {
    let mut h = checked(fails(SetupErrorKind::WrongKey));
    assert!(!h.s.answers().contains(&"save anyway"));
    assert!(h.seen.lock().unwrap().keys.is_empty());
    // try again asks once more; back goes to the field with the key
    h.press(Enter);
    h.s.poll(true);
    assert_eq!(h.seen.lock().unwrap().checks.len(), 2);
    let mut h = checked(fails(SetupErrorKind::NoNetwork));
    assert!(h.s.answers().contains(&"save anyway"));
    h.press(Down);
    h.press(Down);
    h.press(Enter);
    assert_eq!(h.seen.lock().unwrap().keys.len(), 1, "saved anyway");
    let text = h.frame(80, 24, false);
    assert!(text.contains("saved 21 Dec without a check"), "{text}");
}

#[test]
fn a_ready_provider_goes_to_the_question_and_s_skips_the_check() {
    let mut h = H::new(ready()).keys(&[Enter]);
    assert_eq!(h.s.step, Step::Question("nvidia".into()));
    assert_eq!(h.s.answers(), ["check it", "skip the check", "back"]);
    h.press(Char('s'));
    assert!(matches!(h.s.step, Step::Models { .. }));
    assert!(h.seen.lock().unwrap().checks.is_empty(), "no request");
    // a saved key can be replaced or removed here
    let mut h = H::new(ready()).keys(&[Down, Enter]);
    assert!(h.s.answers().contains(&"remove the saved key"));
    for _ in 0..3 {
        h.press(Down);
    }
    h.press(Enter);
    assert_eq!(h.seen.lock().unwrap().removed, ["openrouter"]);
    assert_eq!(h.s.step, Step::Ways);
    let text = h.frame(80, 24, false);
    assert!(
        text.lines()
            .any(|l| l.contains("OpenRouter") && l.contains("needs a key")),
        "{text}"
    );
}

#[test]
fn a_local_server_is_asked_only_after_look() {
    let mut h = H::new(fx()).keys(&[Char('5')]);
    assert_eq!(h.seen.lock().unwrap().local, 0, "not looked for");
    h.press(Enter);
    h.s.poll(true);
    assert_eq!(h.seen.lock().unwrap().local, 1);
    h.press(Enter);
    assert_eq!(
        h.press(Enter),
        Some(End::Started("ollama/llama3.2:3b".into()))
    );
}

#[test]
fn the_claude_plan_is_checked_only_after_the_yes() {
    let mut h = H::new(ready()).keys(&[Down, Down, Enter]);
    assert_eq!(h.s.step, Step::Question(CLAUDE.into()));
    assert!(
        h.seen.lock().unwrap().checks.is_empty(),
        "claude not started"
    );
    h.press(Enter);
    h.s.poll(true);
    assert_eq!(h.seen.lock().unwrap().checks, [(CLAUDE.to_owned(), false)]);
}

/// `[P7]`: a paste without bracketed paste arrives as fast keys, its Enter included: the Enter
/// only ends the field, and step 3 takes no key for 300 ms after it appears and after each key
/// that reaches it, so the tail of a slow paste cannot answer the question.
#[test]
fn an_unbracketed_burst_ending_in_enter_does_not_answer_step_3() {
    let mut h = H::new(fx()).keys(&[Char('2')]);
    let t = h.now + Duration::from_secs(1);
    let ev = |c| KeyEvent::new(c, KeyModifiers::NONE);
    for (i, c) in "planted-key-burst01".chars().enumerate() {
        h.s.key(ev(Char(c)), t + Duration::from_millis(i as u64));
    }
    // the burst's Enter: the field ends (a typed key, not an answer)
    let at = t + Duration::from_millis(30);
    assert_eq!(h.s.key(ev(Enter), at + Duration::from_millis(200)), None);
    assert_eq!(h.s.step, Step::Question("openai".into()));
    // a second Enter and a stray letter inside the quiet window: ignored, and the window grows
    let mut now = at + Duration::from_millis(300);
    for c in [Enter, Char('s'), Down, Enter] {
        now += Duration::from_millis(150);
        assert_eq!(h.s.key(ev(c), now), None);
        assert_eq!(h.s.step, Step::Question("openai".into()));
        assert_eq!(h.s.sel, 0);
    }
    assert!(h.seen.lock().unwrap().checks.is_empty(), "nothing asked");
    // after the window, Enter answers
    h.s.key(ev(Enter), now + QUIET + Duration::from_millis(1));
    assert_eq!(h.s.step, Step::Checking("openai".into()));
    // the burst's own Enter inside the field is FR5's rule: still in the field
    let mut h = H::new(fx()).keys(&[Char('2')]);
    let t = h.now + Duration::from_secs(1);
    h.s.key(ev(Char('a')), t);
    h.s.key(ev(Enter), t + Duration::from_millis(5));
    assert!(h.s.in_field());
}

#[test]
fn a_paste_with_a_line_break_is_refused_and_one_without_is_counted() {
    let h = H::new(fx()).keys(&[Char('2')]).paste("abcdefgh\r\nijkl");
    assert!(h.s.paste_refused && h.s.field.is_empty());
    let mut h = h.paste("  planted-key-9z\n");
    assert!(!h.s.paste_refused);
    assert_eq!(h.s.field.label(), "14 characters");
    // a paste outside the field goes nowhere
    let mut h2 = H::new(fx());
    h2 = h2.paste("planted");
    assert!(h2.s.filter.is_empty());
    h.press(KeyCode::Backspace);
    assert_eq!(h.s.field.label(), "13 characters");
}

/// R11: a planted key typed and pasted through every step that holds it (the field, the
/// question, the check, a failure, the models) appears in no frame, at any size, in either glyph
/// set; and the screen's state has no `Debug` that could print it.
#[test]
fn no_frame_shows_a_character_of_the_planted_key() {
    let tail = "Q7zkW3x9Pv";
    let planted = format!("planted-key-{tail}");
    let planted = planted.as_str();
    let mut fragments: Vec<&str> = (0..tail.len() - 3).map(|i| &tail[i..i + 4]).collect();
    fragments.push(planted);
    let mut frames = Vec::new();
    let mut grab = |h: &mut H| {
        for (w, ht) in [(120, 40), (80, 24), (60, 20), (40, 24)] {
            for ascii in [false, true] {
                frames.push(h.frame(w, ht, ascii));
            }
        }
    };
    // typed
    let mut h = H::new(fails(SetupErrorKind::NoNetwork)).keys(&[Char('2')]);
    for c in planted.chars() {
        h.press(Char(c));
    }
    grab(&mut h);
    h.press(Enter);
    grab(&mut h);
    h.press(Enter);
    grab(&mut h);
    h.s.poll(true);
    grab(&mut h);
    // pasted, accepted
    let mut h = openai(fx(), planted);
    grab(&mut h);
    let mut h = h.keys(&[Enter]).settle();
    grab(&mut h);
    assert_eq!(
        h.seen.lock().unwrap().keys[0].1,
        planted,
        "the action got it"
    );
    // another provider's prefix joined at run time ([P11])
    let mut h = openai(fx(), &format!("{}{planted}", "sk-ant-"));
    grab(&mut h);
    for f in &frames {
        for frag in &fragments {
            assert!(!f.contains(frag), "{frag:?} in a frame:\n{f}");
        }
    }
}

#[test]
fn readme_first_run() {
    for (word, theme) in [("dark", Theme::Dark), ("light", Theme::Light)] {
        let look = Look {
            theme,
            depth: Depth::True,
            ascii: false,
            motion: Motion::Full,
            reader: false,
        };
        let mut h = H::new(fx());
        let frame = crate::theme::with_look(look, || {
            let area = ratatui::layout::Rect::new(0, 0, 80, 24);
            let mut buf = ratatui::buffer::Buffer::empty(area);
            ratatui::widgets::Widget::render(Paragraph::new(h.s.lines(80, 24)), area, &mut buf);
            format!("{buf:?}")
        });
        insta::assert_snapshot!(format!("readme_first_run_{word}"), frame);
    }
}

#[test]
fn the_reading_sentence_follows_the_build() {
    let flat = |h: &mut H| {
        h.frame(120, 40, false)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut f = fx();
    f.read = Reading {
        phase: ReadingPhase::Done,
        done: 0,
        total: 0,
    };
    let mut h = H::new(f.clone());
    assert!(flat(&mut h).contains("It already knows tamarind."));
    let mut h2 = H::new(fx());
    assert!(flat(&mut h2).contains("It is reading tamarind now; that needs no model."));
    h2.s.setup.reading = Box::new(|| Reading {
        phase: ReadingPhase::Done,
        done: 0,
        total: 0,
    });
    assert!(flat(&mut h2).contains("It has read tamarind; that needed no model."));
    h.s.setup.knowledge = false;
    assert!(flat(&mut h).contains("To talk about tamarind, it needs a model."));
}
