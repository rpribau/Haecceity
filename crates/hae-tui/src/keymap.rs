//! Keybinds: action name → key alternatives, defaults merged with `tui.keybinds`.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// User-visible actions (names match the `tui.keybinds` config keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Submit,
    Steer,
    Newline,
    Interrupt,
    AgentCycle,
    ModeCycle,
    ThinkingToggle,
    DisplayThinking,
    PageUp,
    PageDown,
    MessagesFirst,
    MessagesLast,
    InputClear,
    Evidence,
    Exit,
}

/// Two Escs this close open the list of `/rewind` (REWIND.md §11.5).
pub(crate) const ESC_PAIR: std::time::Duration = std::time::Duration::from_millis(500);

const DEFAULTS: &[(&str, Action, &str)] = &[
    ("input_submit", Action::Submit, "enter"),
    // Ctrl+S everywhere; Ctrl+Enter only where the terminal reports it
    ("input_steer", Action::Steer, "ctrl+s,ctrl+enter"),
    (
        "input_newline",
        Action::Newline,
        "shift+enter,alt+enter,ctrl+j",
    ),
    ("session_interrupt", Action::Interrupt, "esc"),
    ("agent_cycle", Action::AgentCycle, "tab"),
    // `normalize` turns BackTab into this, so both forms a terminal sends reach it
    ("mode_cycle", Action::ModeCycle, "shift+tab"),
    ("thinking_toggle", Action::ThinkingToggle, "ctrl+t"),
    ("display_thinking", Action::DisplayThinking, "ctrl+o"),
    ("messages_page_up", Action::PageUp, "pageup"),
    ("messages_page_down", Action::PageDown, "pagedown"),
    // a Mac keyboard has no Home/End, so its first key (the one the scroll indicator names) differs
    (
        "messages_first",
        Action::MessagesFirst,
        if cfg!(target_os = "macos") {
            "alt+pageup,ctrl+home"
        } else {
            "ctrl+home,alt+pageup"
        },
    ),
    (
        "messages_last",
        Action::MessagesLast,
        if cfg!(target_os = "macos") {
            "alt+pagedown,ctrl+end"
        } else {
            "ctrl+end,alt+pagedown"
        },
    ),
    ("input_clear", Action::InputClear, "ctrl+c"),
    // not a bare letter: a bound key never reaches the editor (V0.2-UX.md §E)
    ("evidence", Action::Evidence, "ctrl+g"),
    ("app_exit", Action::Exit, "ctrl+d"),
];

/// Keys that always keep their action, whatever `tui.keybinds` says, so a turn can always be
/// interrupted and hae quit (T27-010). Checked before every other binding.
const LOCKED: &[(Action, &str)] = &[
    (Action::Interrupt, "esc"),
    (Action::InputClear, "ctrl+c"),
    (Action::Exit, "ctrl+d"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    code: KeyCode,
    mods: KeyModifiers,
}

pub(crate) struct Keymap {
    bindings: Vec<(Key, Action)>,
    /// The first key of `messages_last` as configured, for the scroll indicator.
    last_key: Option<String>,
    /// Each action's first configured key, as `/help`'s keys place names it (TD4).
    names: Vec<(Action, String)>,
}

impl Keymap {
    pub(crate) fn new(overrides: &BTreeMap<String, String>) -> Self {
        let mut bindings: Vec<(Key, Action)> = LOCKED
            .iter()
            .filter_map(|(action, spec)| Some((parse_key(spec)?, *action)))
            .collect();
        let mut last_key = None;
        let mut names = Vec::new();
        for (name, action, default) in DEFAULTS {
            let spec = overrides.get(*name).map_or(*default, String::as_str);
            if spec.trim() == "none" {
                continue;
            }
            names.extend(
                spec.split(',')
                    .find(|k| parse_key(k).is_some())
                    .map(|k| (*action, key_name(k))),
            );
            if *action == Action::MessagesLast {
                last_key = spec
                    .split(',')
                    .find(|k| parse_key(k).is_some())
                    .map(|k| k.trim().to_ascii_lowercase().replace("pagedown", "pgdn"));
            }
            bindings.extend(spec.split(',').filter_map(parse_key).map(|k| (k, *action)));
        }
        Self {
            bindings,
            last_key,
            names,
        }
    }

    /// The key a person presses for `action` (its first configured one), `None` when unbound.
    /// The locked keys (esc, ctrl+c, ctrl+d) always work, so they are named even when unbound.
    pub(crate) fn name(&self, action: Action) -> Option<String> {
        (self
            .names
            .iter()
            .find(|(a, _)| *a == action)
            .map(|(_, n)| n.clone()))
        .or_else(|| {
            LOCKED
                .iter()
                .find(|(a, _)| *a == action)
                .map(|(_, k)| (*k).to_owned())
        })
    }

    /// The key the scroll indicator names for jumping to the bottom (`ctrl+end`, `alt+pgdn`).
    pub(crate) fn last_key(&self) -> Option<&str> {
        self.last_key.as_deref()
    }

    pub(crate) fn action(&self, ev: &KeyEvent) -> Option<Action> {
        let key = normalize(ev.code, ev.modifiers);
        self.bindings
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, action)| *action)
    }
}

/// A key spec as a person reads it: lower case, `pgup`/`pgdn`.
fn key_name(spec: &str) -> String {
    spec.trim()
        .to_ascii_lowercase()
        .replace("pagedown", "pgdn")
        .replace("pageup", "pgup")
}

/// Terminals disagree on SHIFT for printable chars (`A` vs `shift+a`), so chars ignore it.
fn normalize(code: KeyCode, mods: KeyModifiers) -> Key {
    let mods = mods & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    match code {
        KeyCode::Char(c) => Key {
            code: KeyCode::Char(c.to_ascii_lowercase()),
            mods: mods - KeyModifiers::SHIFT,
        },
        KeyCode::BackTab => Key {
            code: KeyCode::Tab,
            mods: mods | KeyModifiers::SHIFT,
        },
        code => Key { code, mods },
    }
}

/// `ctrl+t`, `shift+enter`, `pageup`, `f2`, `x`. shortcut: `<leader>` chords are not
/// supported and such entries are ignored; add a leader state machine when needed.
fn parse_key(spec: &str) -> Option<Key> {
    let spec = spec.trim().to_ascii_lowercase();
    let mut parts: Vec<&str> = spec.split('+').collect();
    let name = parts.pop()?;
    let mut mods = KeyModifiers::NONE;
    for m in parts {
        mods |= match m {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "meta" | "option" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return None,
        };
    }
    let code = match name {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "pgup" => KeyCode::PageUp,
        "pagedown" | "pgdn" => KeyCode::PageDown,
        "space" => KeyCode::Char(' '),
        f if f.starts_with('f') && f.len() > 1 => KeyCode::F(f[1..].parse().ok()?),
        c if c.chars().count() == 1 => KeyCode::Char(c.chars().next()?),
        _ => return None,
    };
    Some(normalize(code, mods))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_and_none() {
        let map = BTreeMap::from([
            ("agent_cycle".to_owned(), "none".to_owned()),
            ("thinking_toggle".to_owned(), "f2, ctrl+shift+k".to_owned()),
        ]);
        let km = Keymap::new(&map);
        let ev = |c, m| KeyEvent::new(c, m);
        assert_eq!(km.action(&ev(KeyCode::Tab, KeyModifiers::NONE)), None);
        assert_eq!(
            km.action(&ev(KeyCode::F(2), KeyModifiers::NONE)),
            Some(Action::ThinkingToggle)
        );
        assert_eq!(
            km.action(&ev(
                KeyCode::Char('K'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Action::ThinkingToggle)
        );
        assert_eq!(
            km.action(&ev(KeyCode::Char('t'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(parse_key("<leader>c"), None);
    }

    #[test]
    fn messages_first_and_last_have_two_keys_each() {
        let km = Keymap::new(&BTreeMap::new());
        let ev = |c, m| KeyEvent::new(c, m);
        let (ctrl, alt) = (KeyModifiers::CONTROL, KeyModifiers::ALT);
        for (key, action) in [
            (ev(KeyCode::Home, ctrl), Action::MessagesFirst),
            (ev(KeyCode::PageUp, alt), Action::MessagesFirst),
            (ev(KeyCode::End, ctrl), Action::MessagesLast),
            (ev(KeyCode::PageDown, alt), Action::MessagesLast),
        ] {
            assert_eq!(km.action(&key), Some(action));
        }
        let first = if cfg!(target_os = "macos") {
            "alt+pgdn"
        } else {
            "ctrl+end"
        };
        assert_eq!(km.last_key(), Some(first));

        let map = BTreeMap::from([("messages_last".to_owned(), " <leader>x, F5".to_owned())]);
        let km = Keymap::new(&map);
        assert_eq!(km.action(&ev(KeyCode::End, ctrl)), None);
        assert_eq!(
            km.action(&ev(KeyCode::F(5), KeyModifiers::NONE)),
            Some(Action::MessagesLast)
        );
        assert_eq!(km.last_key(), Some("f5"));
        let map = BTreeMap::from([("messages_last".to_owned(), "none".to_owned())]);
        assert_eq!(Keymap::new(&map).last_key(), None);
    }

    #[test]
    fn mode_cycle_is_shift_tab_in_both_forms() {
        let km = Keymap::new(&BTreeMap::new());
        let ev = |c, m| KeyEvent::new(c, m);
        for key in [
            ev(KeyCode::BackTab, KeyModifiers::NONE),
            ev(KeyCode::BackTab, KeyModifiers::SHIFT),
            ev(KeyCode::Tab, KeyModifiers::SHIFT),
        ] {
            assert_eq!(km.action(&key), Some(Action::ModeCycle), "{key:?}");
        }
        assert_eq!(
            km.action(&ev(KeyCode::Tab, KeyModifiers::NONE)),
            Some(Action::AgentCycle)
        );
        let map = BTreeMap::from([("mode_cycle".to_owned(), "f3".to_owned())]);
        let km = Keymap::new(&map);
        assert_eq!(km.action(&ev(KeyCode::BackTab, KeyModifiers::NONE)), None);
        assert_eq!(
            km.action(&ev(KeyCode::F(3), KeyModifiers::NONE)),
            Some(Action::ModeCycle)
        );
    }

    #[test]
    fn evidence_is_ctrl_g() {
        let km = Keymap::new(&BTreeMap::new());
        let ev = |c, m| KeyEvent::new(c, m);
        assert_eq!(
            km.action(&ev(KeyCode::Char('g'), KeyModifiers::CONTROL)),
            Some(Action::Evidence)
        );
        assert_eq!(km.action(&ev(KeyCode::Char('g'), KeyModifiers::NONE)), None);
    }

    /// T27-010: unbinding or rebinding Esc, ctrl+c and ctrl+d does not take them away.
    #[test]
    fn interrupt_and_quit_stay_reachable() {
        let map = BTreeMap::from([
            ("session_interrupt".to_owned(), "none".to_owned()),
            ("input_clear".to_owned(), "none".to_owned()),
            ("app_exit".to_owned(), "none".to_owned()),
            (
                "input_submit".to_owned(),
                "esc,ctrl+c,ctrl+d,enter".to_owned(),
            ),
        ]);
        let km = Keymap::new(&map);
        let ev = |c, m| KeyEvent::new(c, m);
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(
            km.action(&ev(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::Interrupt)
        );
        assert_eq!(
            km.action(&ev(KeyCode::Char('c'), ctrl)),
            Some(Action::InputClear)
        );
        assert_eq!(km.action(&ev(KeyCode::Char('d'), ctrl)), Some(Action::Exit));
        assert_eq!(
            km.action(&ev(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Action::Submit)
        );
    }
}
