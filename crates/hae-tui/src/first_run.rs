//! The guided first run (docs/design/V0.3.1.md §5.1, §5.5, FR3; the approved frames are
//! `examples/setup_mock`, `docs/design/tui-mock/setup-*`): from a fresh install to a first answer
//! in five steps. Choose a provider (what is ready now first); type or paste its key (FR5's
//! [`SecretField`]: the field shows a count, never a character); answer the question that names
//! the host before the one check request; choose a model from the provider's own list (measured
//! first, any id typed); start. No engine runs: the screen takes its data and its actions from the
//! binary ([`Setup`]) and returns the model it saved; `hae` then opens the session.
//!
//! The key lives in the field, then in [`Screen::typed`] until it is saved or the step is left; it
//! is handed to the actions by reference and dropped. No branch formats an event, the field or
//! the key, and nothing here logs.

use std::io::{self, stdout};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use hae_config::keys::Secret;
use hae_protocol::visible;
use hae_protocol::wire::{
    LocalServer, Reading, ReadingPhase, SetupCheck, SetupCheckLevel, SetupCli, SetupErrorKind,
    SetupKeySource, SetupKeyState, SetupModelsResult, SetupProvider,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::chrome::{self, Grid, L, LABEL, MARGIN, Segment, cut, lr, pad, pad_to, styled, wrap};
use crate::secret::{Outcome, SecretField};
use crate::theme::{self, Glyph, Role};

/// The one check of step 3 (FR2's `setup::check`): the model list with the key given (a key just
/// typed, not saved) or, with `None`, with the key the provider has.
pub type CheckFn = Arc<dyn Fn(&str, Option<&Secret>) -> SetupModelsResult + Send + Sync>;
/// FR2's `setup::find_local`: what answers on this machine's usual ports.
pub type LocalFn = Arc<dyn Fn() -> Vec<LocalServer> + Send + Sync>;
/// An action on a provider or a model reference; its error is one line for the screen.
pub type ActFn = Box<dyn Fn(&str) -> Result<(), String> + Send>;
/// Saves a provider's key; its error is one line for the screen.
pub type SaveKeyFn = Box<dyn Fn(&str, &Secret) -> Result<(), String> + Send>;
/// A provider's built-in list and how many of its first ids are measured.
pub type BuiltinFn = Box<dyn Fn(&str) -> (Vec<String>, usize) + Send>;

/// What the screen shows and what it can do, from the binary (the TUI depends on protocol and
/// config only).
pub struct Setup {
    /// The project's folder name.
    pub project: String,
    /// FR2's rows, in the order of §5.1.
    pub providers: Vec<SetupProvider>,
    /// The main model now: (provider, id).
    pub model: (String, String),
    /// Where saved keys are kept and where `model` is written, as shown (`~/…`).
    pub key_file: String,
    pub config_file: String,
    /// The knowledge core is on (the reading is about to start, not off).
    pub knowledge: bool,
    /// `hae setup`: the person chose to come here; the provider in use is marked.
    pub again: bool,
    /// The doctor's rows; the failing ones are shown.
    pub checks: Vec<SetupCheck>,
    /// Unix seconds now (fixed in tests).
    pub now: u64,
    pub reading: Box<dyn Fn() -> Reading + Send>,
    pub local: LocalFn,
    pub check: CheckFn,
    /// Saves a key that was checked, or that the person chose to save without a check.
    pub save_key: SaveKeyFn,
    pub remove_key: ActFn,
    /// Writes `model` (`<provider>/<id>`) in the user's config.
    pub save_model: ActFn,
    /// The built-in list of a provider and how many of its first ids are measured (no
    /// request): after "skip the check" or "save without checking".
    pub builtin_models: BuiltinFn,
}

/// How the set-up ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// `model` was saved (`<provider>/<id>`): open the session.
    Started(String),
    /// Esc at step 1 (or Ctrl+C): nothing more is written.
    Left,
}

const CLAUDE: &str = "claude-subscription";
const LOCAL_ROW: &str = "local";
const LOCALS: [(&str, &str, &str); 4] = [
    ("ollama", "Ollama", "localhost:11434"),
    ("lmstudio", "LM Studio", "localhost:1234"),
    ("vllm", "vLLM", "localhost:8000"),
    ("llamacpp", "llama.cpp", "localhost:8080"),
];
/// Public key prefixes: a key that starts like another provider's is pointed out first (§5.5).
const PREFIXES: [(&str, &str); 3] = [
    ("nvapi-", "NVIDIA"),
    ("sk-ant-", "Anthropic"),
    ("sk-or-", "OpenRouter"),
];
/// `[P7]`: step 3 takes no key this long after it appears and after the last key that reached it
/// (a slow paste's tail).
pub(crate) const QUIET: Duration = Duration::from_millis(300);
const ARROWS: Glyph = Glyph("↑↓", "up/down");
const FOCUS: Glyph = theme::LIT;

/// A row of step 1.
#[derive(Clone, Debug)]
struct Row {
    id: String,
    label: String,
    state: String,
    ready: bool,
    takes_key: bool,
    main: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    None,
    Wait,
    Fail,
    Run,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// 1. Choose a provider.
    Ways,
    /// The local row: look on this machine?
    Look,
    /// The usual ports are being asked.
    Asking,
    /// What answered.
    Local(Vec<LocalServer>),
    /// 2. The key field.
    Key(String),
    /// 3. The question that names the host.
    Question(String),
    /// The check request is out.
    Checking(String),
    /// The check (or the save) failed.
    Failed {
        id: String,
        kind: Option<SetupErrorKind>,
        label: &'static str,
        words: String,
        said: Option<String>,
    },
    /// 4. The models.
    Models {
        id: String,
        all: Vec<String>,
        measured: usize,
    },
}

enum Job {
    Local(Vec<LocalServer>),
    Checked(SetupModelsResult),
}

/// The screen's state. Not `Debug`: it holds the key.
pub struct Screen {
    setup: Setup,
    step: Step,
    sel: usize,
    filter: String,
    field: SecretField,
    /// The key once the field was submitted; back into the field when the person goes back.
    typed: Option<Secret>,
    paste_refused: bool,
    /// A line at the top of the models step: (needs the person, label, text).
    note: Option<(bool, &'static str, String)>,
    /// Why `model` was not saved.
    refused: Option<String>,
    /// `[P7]`: keys before this are not answers.
    quiet_until: Option<Instant>,
    pending: Option<(mpsc::Receiver<Job>, Instant)>,
    /// The reading was seen in a phase before `done` (it read something now).
    was_reading: bool,
}

fn date(secs: u64) -> String {
    // `YYYY-MM-DD` to `21 Dec`, as the approved frames write it
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let d = hae_config::keys::date(secs);
    let mut parts = d.split('-').skip(1);
    let m: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
    let day: u32 = parts.next().and_then(|d| d.parse().ok()).unwrap_or(1);
    format!("{day} {}", MONTHS[(m.clamp(1, 12)) - 1])
}

/// `https://api.openai.com` → `api.openai.com`.
fn host_part(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, h)| h)
}

impl Screen {
    pub fn new(setup: Setup) -> Screen {
        let mut s = Screen {
            setup,
            step: Step::Ways,
            sel: 0,
            filter: String::new(),
            field: SecretField::new(),
            typed: None,
            paste_refused: false,
            note: None,
            refused: None,
            quiet_until: None,
            pending: None,
            was_reading: false,
        };
        s.sel = s.start();
        s
    }

    fn provider(&self, id: &str) -> Option<&SetupProvider> {
        self.setup.providers.iter().find(|p| p.id == id)
    }

    fn label(&self, id: &str) -> String {
        if id == CLAUDE {
            return "Claude plan".into();
        }
        LOCALS
            .iter()
            .find(|l| l.0 == id)
            .map(|l| l.1.to_owned())
            .or_else(|| self.provider(id).map(|p| visible(&p.label)))
            .unwrap_or_else(|| visible(id))
    }

    /// Where the check of `id` goes, as the question names it.
    fn host(&self, id: &str) -> String {
        self.provider(id)
            .and_then(|p| p.host.as_deref())
            .map_or_else(|| visible(id), |h| visible(host_part(h)))
    }

    fn host_note(&self, id: &str) -> Option<String> {
        self.provider(id)
            .and_then(|p| p.host_note.as_deref())
            .map(visible)
    }

    /// The rows of §5.1, unsorted: the providers that take a key, one row for the local
    /// servers, the Claude plan last.
    fn all_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut claude = None;
        let mut local = false;
        for p in &self.setup.providers {
            if LOCALS.iter().any(|l| l.0 == p.id) {
                if !local {
                    local = true;
                    rows.push(Row {
                        id: LOCAL_ROW.into(),
                        label: "A local server".into(),
                        state: "not looked for".into(),
                        ready: false,
                        takes_key: false,
                        main: false,
                    });
                }
                continue;
            }
            if p.id == CLAUDE {
                let found = p.cli == Some(SetupCli::Found);
                claude = Some(Row {
                    id: CLAUDE.into(),
                    label: "Claude plan".into(),
                    state: if found {
                        "claude found"
                    } else {
                        "claude not found"
                    }
                    .into(),
                    ready: found,
                    takes_key: false,
                    main: p.main,
                });
                continue;
            }
            if p.key == SetupKeyState::NotNeeded {
                continue;
            }
            let ready = p.key == SetupKeyState::Set;
            let mut state = match p.key_source {
                Some(SetupKeySource::File) => format!(
                    "key saved {}",
                    date(p.saved_at_ms.unwrap_or(self.setup.now * 1000) / 1000)
                ),
                Some(SetupKeySource::Config) => "key in your settings file".into(),
                Some(SetupKeySource::Env) => match p.key_vars.first() {
                    Some(var) => format!("key in {}", visible(var)),
                    None => "key in an env file".into(),
                },
                // A provider of your own that names no variable is used without a key.
                None if p.key_vars.is_empty() => "no key saved".into(),
                None => "needs a key".into(),
            };
            if self.setup.again && p.main && ready {
                state.push_str(&format!(" {} in use", theme::glyph(theme::SEP)));
            }
            rows.push(Row {
                id: p.id.clone(),
                label: visible(&p.label),
                state,
                ready,
                takes_key: true,
                main: p.main,
            });
        }
        rows.extend(claude);
        rows
    }

    /// The rows in the order shown: ready now first, each group in the order of §5.1.
    fn rows(&self) -> Vec<Row> {
        let f = self.filter.to_lowercase();
        let mut v: Vec<Row> = (self.all_rows().into_iter())
            .filter(|r| r.label.to_lowercase().contains(&f))
            .collect();
        v.sort_by_key(|r| !r.ready);
        v
    }

    /// The main model's provider when ready, else the first ready row that takes a key, else
    /// NVIDIA; never the Claude plan.
    fn start(&self) -> usize {
        let rows = self.rows();
        rows.iter()
            .position(|r| r.main && r.ready && r.id != CLAUDE)
            .or_else(|| rows.iter().position(|r| r.ready && r.takes_key))
            .or_else(|| rows.iter().position(|r| r.id == "nvidia"))
            .unwrap_or(0)
    }

    fn models(&self) -> Vec<String> {
        match &self.step {
            Step::Models { all, .. } => {
                let f = self.filter.to_lowercase();
                (all.iter())
                    .filter(|m| m.to_lowercase().contains(&f))
                    .cloned()
                    .collect()
            }
            _ => vec![],
        }
    }

    /// The rows Enter can act on: the listed models, or the typed text when none matches.
    fn choices(&self) -> Vec<String> {
        let mut v = self.models();
        let typed = self.filter.trim();
        if v.is_empty() && matches!(self.step, Step::Models { .. }) && !typed.is_empty() {
            v.push(format!("\u{0}{typed}"));
        }
        v
    }

    fn stored(&self, id: &str) -> bool {
        self.provider(id)
            .is_some_and(|p| p.key_source == Some(SetupKeySource::File))
    }

    /// The answers of a question, in order (chosen with the arrows and Enter only).
    fn answers(&self) -> Vec<&'static str> {
        match &self.step {
            Step::Look => vec!["look", "back"],
            Step::Question(_) if self.typed.is_some() => {
                vec!["check it", "save without checking", "back"]
            }
            Step::Question(id) if self.stored(id) => vec![
                "check it",
                "skip the check",
                "type another key",
                "remove the saved key",
                "back",
            ],
            Step::Question(_) => vec!["check it", "skip the check", "back"],
            Step::Failed { id, .. } if id == CLAUDE => vec!["back"],
            Step::Failed { kind: None, .. } => vec!["type another key", "back"],
            Step::Failed { kind, .. } if self.may_save(*kind) => {
                vec!["try again", "type another key", "save anyway", "back"]
            }
            Step::Failed { id, .. } if !self.takes_key(id) => vec!["try again", "back"],
            Step::Failed { .. } => vec!["try again", "type another key", "back"],
            _ => vec![],
        }
    }

    fn takes_key(&self, id: &str) -> bool {
        self.provider(id)
            .is_some_and(|p| p.key != SetupKeyState::NotNeeded)
    }

    /// Save anyway: for a typed key after a network kind of failure or 429, never a refusal.
    fn may_save(&self, kind: Option<SetupErrorKind>) -> bool {
        use SetupErrorKind as K;
        self.typed.is_some()
            && matches!(
                kind,
                Some(K::NoNetwork | K::Proxy | K::Tls | K::RateLimited)
            )
    }

    fn row_count(&self) -> usize {
        match &self.step {
            Step::Ways => self.rows().len(),
            Step::Local(found) => found.len(),
            Step::Models { .. } => self.choices().len(),
            _ => self.answers().len(),
        }
    }

    /// The key field has the keys (bracketed paste is on only then).
    pub fn in_field(&self) -> bool {
        matches!(self.step, Step::Key(_))
    }

    /// One key at `now`; `Some` when the set-up ends.
    pub fn key(&mut self, key: KeyEvent, now: Instant) -> Option<End> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if self.in_field() {
            match self.field.key(key, now) {
                Outcome::Editing => {
                    if matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace) {
                        self.paste_refused = false;
                    }
                }
                Outcome::Cancel => return self.back(),
                Outcome::Submit if self.field.is_empty() => {}
                Outcome::Submit => {
                    self.typed = Some(self.field.take());
                    self.ask(now);
                }
            }
            return None;
        }
        if let Step::Question(_) = self.step
            && self.quiet_until.is_some_and(|t| now < t)
        {
            // a paste's tail, or a key pressed too soon: not an answer, and the wait goes on
            self.quiet_until = Some(now + QUIET);
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c' | 'd') if ctrl => return Some(End::Left),
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.sel = 0;
            }
            KeyCode::Esc => return self.back(),
            KeyCode::Up => self.sel = self.sel.saturating_sub(1),
            KeyCode::Down => self.sel = (self.sel + 1).min(self.row_count().saturating_sub(1)),
            KeyCode::PageDown => {
                self.sel = (self.sel + 10).min(self.row_count().saturating_sub(1));
            }
            KeyCode::PageUp => self.sel = self.sel.saturating_sub(10),
            KeyCode::Backspace => {
                self.filter.pop();
                self.sel = 0;
            }
            KeyCode::Enter => return self.enter(now),
            KeyCode::Char(c @ '1'..='9') if self.filter.is_empty() && self.step == Step::Ways => {
                let i = c as usize - '1' as usize;
                if i < self.row_count() {
                    self.sel = i;
                    return self.enter(now);
                }
            }
            KeyCode::Char('s')
                if matches!(self.step, Step::Question(_)) && self.typed.is_none() =>
            {
                // a ready provider: `s` skips the check; a typed key has no letter answer
                self.sel = 1;
                return self.enter(now);
            }
            KeyCode::Char(c)
                if !ctrl
                    && !c.is_control()
                    && matches!(self.step, Step::Ways | Step::Models { .. }) =>
            {
                self.filter.push(c);
                self.sel = 0;
            }
            _ => {}
        }
        None
    }

    /// A paste (one event): to the key field only, trimmed; a line break inside refuses it.
    pub fn paste(&mut self, text: &str, now: Instant) {
        if !self.in_field() {
            return;
        }
        let t = text.trim();
        if t.contains(['\n', '\r']) {
            self.paste_refused = true;
        } else {
            self.field.paste(t, now);
            self.paste_refused = false;
        }
    }

    fn ask(&mut self, now: Instant) {
        if let Step::Key(id) = &self.step {
            self.step = Step::Question(id.clone());
        }
        self.sel = 0;
        self.quiet_until = Some(now + QUIET);
    }

    fn back_to_list(&mut self) {
        self.step = Step::Ways;
        self.typed = None;
        self.field = SecretField::new();
        self.note = None;
        self.refused = None;
        self.filter.clear();
        self.pending = None;
        self.sel = self.start();
    }

    /// Esc: one step back; at step 1 the person leaves with nothing written.
    fn back(&mut self) -> Option<End> {
        self.sel = 0;
        self.pending = None;
        match self.step.clone() {
            Step::Ways => return Some(End::Left),
            Step::Question(id) | Step::Failed { id, .. } if self.typed.is_some() => {
                // the key goes back into the field, to be corrected
                if let Some(k) = self.typed.take() {
                    self.field = SecretField::new();
                    self.field.paste(k.expose(), Instant::now() - QUIET);
                }
                self.step = Step::Key(id);
            }
            Step::Checking(id) => self.step = Step::Question(id),
            _ => self.back_to_list(),
        }
        None
    }

    fn answer(&self) -> &'static str {
        self.answers().get(self.sel).copied().unwrap_or("back")
    }

    fn models_step(&mut self, id: &str, all: Vec<String>, measured: usize) {
        let (main_provider, main_id) = &self.setup.model;
        let default = if main_provider == id {
            main_id.clone()
        } else if id == hae_config::DEFAULT_PROVIDER {
            (hae_config::DEFAULT_MODEL.split_once('/'))
                .map_or_else(String::new, |(_, m)| m.to_owned())
        } else {
            String::new()
        };
        self.filter.clear();
        self.sel = all.iter().position(|m| *m == default).unwrap_or(0);
        self.step = Step::Models {
            id: id.to_owned(),
            all,
            measured,
        };
    }

    /// The built-in list, after a step that sent no request.
    fn builtin(&mut self, id: &str) {
        let (all, measured) = (self.setup.builtin_models)(id);
        let all: Vec<String> = all.iter().map(|m| visible(m)).collect();
        let measured = measured.min(all.len());
        self.models_step(id, all, measured);
    }

    fn mark_saved(&mut self, id: &str) {
        let now = self.setup.now;
        if let Some(p) = self.setup.providers.iter_mut().find(|p| p.id == id) {
            if p.key_source.is_none() {
                p.key_source = Some(SetupKeySource::File);
            }
            if p.key_source == Some(SetupKeySource::File) {
                p.saved_at_ms = Some(now * 1000);
            }
            p.key = SetupKeyState::Set;
        }
    }

    /// Saves the typed key; the error is said on the failed step.
    fn save_typed(&mut self, id: &str) -> bool {
        let Some(key) = self.typed.as_ref() else {
            return true;
        };
        match (self.setup.save_key)(id, key) {
            Ok(()) => {
                self.typed = None;
                self.mark_saved(id);
                true
            }
            Err(e) => {
                self.step = Step::Failed {
                    id: id.to_owned(),
                    kind: None,
                    label: "unsaved",
                    words: visible(&e),
                    said: None,
                };
                self.sel = 0;
                false
            }
        }
    }

    fn saved_unchecked(&mut self, id: &str) {
        if self.save_typed(id) {
            self.note = Some((
                true,
                "key",
                format!(
                    "saved {} without a check, in {}",
                    date(self.setup.now),
                    self.setup.key_file
                ),
            ));
            self.builtin(id);
        }
    }

    fn checking(&mut self, id: &str) {
        let (tx, rx) = mpsc::channel();
        let check = self.setup.check.clone();
        let id_owned = id.to_owned();
        // a copy for the request's thread, dropped when it returns
        let key = self
            .typed
            .as_ref()
            .map(|k| Secret::new(k.expose().to_owned()));
        std::thread::spawn(move || {
            let answer = check(&id_owned, key.as_ref());
            drop(key);
            let _ = tx.send(Job::Checked(answer));
        });
        self.pending = Some((rx, Instant::now()));
        self.step = Step::Checking(id.to_owned());
        self.sel = 0;
    }

    fn enter(&mut self, now: Instant) -> Option<End> {
        match self.step.clone() {
            Step::Ways => {
                let row = self.rows().get(self.sel).cloned()?;
                self.filter.clear();
                self.sel = 0;
                self.step = match row.id.as_str() {
                    LOCAL_ROW => Step::Look,
                    CLAUDE if !row.ready => Step::Failed {
                        id: CLAUDE.into(),
                        kind: Some(SetupErrorKind::Other),
                        label: "missing",
                        words: "claude was not found on PATH. Install Claude Code, sign in with \
                                it, then run hae setup."
                            .into(),
                        said: None,
                    },
                    id if row.takes_key && !row.ready => Step::Key(id.to_owned()),
                    id => {
                        self.quiet_until = None;
                        Step::Question(id.to_owned())
                    }
                };
            }
            Step::Look => {
                if self.answer() == "look" {
                    let (tx, rx) = mpsc::channel();
                    let local = self.setup.local.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(Job::Local(local()));
                    });
                    self.pending = Some((rx, now));
                    self.step = Step::Asking;
                } else {
                    self.back_to_list();
                }
                self.sel = 0;
            }
            Step::Local(found) => {
                let server = found.get(self.sel)?;
                let all = (server.models.iter()).map(|m| visible(m)).collect();
                self.models_step(&server.provider.clone(), all, 0);
            }
            Step::Question(id) => match self.answer() {
                "check it" => self.checking(&id),
                "back" => return self.back(),
                "type another key" => {
                    self.field = SecretField::new();
                    self.step = Step::Key(id);
                }
                "remove the saved key" => match (self.setup.remove_key)(&id) {
                    Ok(()) => {
                        if let Some(p) = self.setup.providers.iter_mut().find(|p| p.id == id) {
                            p.key = SetupKeyState::NotSet;
                            p.key_source = None;
                            p.saved_at_ms = None;
                        }
                        self.back_to_list();
                    }
                    Err(e) => {
                        self.step = Step::Failed {
                            id,
                            kind: None,
                            label: "failed",
                            words: visible(&e),
                            said: None,
                        };
                        self.sel = 0;
                    }
                },
                // save without checking (a typed key), or skip the check (a ready provider)
                _ if self.typed.is_some() => self.saved_unchecked(&id),
                _ => self.builtin(&id),
            },
            Step::Failed { id, .. } => match self.answer() {
                "try again" => self.checking(&id),
                "type another key" => {
                    self.typed = None;
                    self.field = SecretField::new();
                    self.step = Step::Key(id);
                    self.sel = 0;
                }
                "save anyway" => self.saved_unchecked(&id),
                _ => return self.back(),
            },
            Step::Models { id, .. } => {
                let m = self.choices().get(self.sel).cloned()?;
                let model = format!("{id}/{}", m.trim_start_matches('\u{0}'));
                match (self.setup.save_model)(&model) {
                    Ok(()) => return Some(End::Started(model)),
                    Err(e) => self.refused = Some(visible(&e)),
                }
            }
            Step::Key(_) | Step::Asking | Step::Checking(_) => {}
        }
        None
    }

    /// What came back from a request: the ports, a check. `wait`: block until it does (tests).
    pub fn poll(&mut self, wait: bool) {
        let Some((rx, _)) = &self.pending else {
            return;
        };
        let job = if wait {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(job) => Some(job),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        self.pending = None;
        match (job, self.step.clone()) {
            (Some(Job::Local(found)), Step::Asking) => {
                self.sel = 0;
                self.step = Step::Local(found);
            }
            (Some(Job::Checked(c)), Step::Checking(id)) => self.checked(&id, c),
            (None, Step::Checking(id)) => self.checked(
                &id,
                SetupModelsResult {
                    models: vec![],
                    error: Some("the check stopped without an answer".into()),
                    measured: None,
                    key_verified: None,
                    error_kind: Some(SetupErrorKind::Other),
                },
            ),
            (None, Step::Asking) => self.step = Step::Local(vec![]),
            _ => {}
        }
    }

    fn checked(&mut self, id: &str, c: SetupModelsResult) {
        let host = self.host(id);
        if let Some(error) = c.error.filter(|_| c.key_verified != Some(false)) {
            let (words, said) = match error.split_once('\n') {
                Some((w, s)) => (visible(w), Some(visible(s)).filter(|s| !s.is_empty())),
                None => (visible(&error), None),
            };
            use SetupErrorKind as K;
            let label = match c.error_kind {
                Some(K::WrongKey) => "refused",
                Some(K::NoCredit) => "credit",
                Some(K::RateLimited) => "limited",
                Some(K::Proxy) => "proxy",
                Some(K::Tls) => "tls",
                Some(K::NoNetwork) => "offline",
                _ => "failed",
            };
            self.step = Step::Failed {
                id: id.to_owned(),
                kind: c.error_kind.or(Some(K::Other)),
                label,
                words,
                said,
            };
            self.sel = 0;
            return;
        }
        let unproved = c.key_verified == Some(false);
        let typed = self.typed.is_some();
        if !self.save_typed(id) {
            return;
        }
        let text = if unproved {
            format!(
                "{host} answered, but it gives its model list to anyone, so this does not prove \
                 the key. Your first message will."
            )
        } else if id == CLAUDE {
            "claude is signed in".to_owned()
        } else if typed {
            format!(
                "{host} accepted the key; saved {} in {}",
                date(self.setup.now),
                self.setup.key_file
            )
        } else {
            format!("{host} accepted the key")
        };
        self.note = Some((unproved, "key", text));
        let all: Vec<String> = c.models.iter().map(|m| visible(m)).collect();
        let measured = (c.measured.unwrap_or(0) as usize).min(all.len());
        self.models_step(id, all, measured);
    }

    // -----------------------------------------------------------------------------------------
    // Drawing
    // -----------------------------------------------------------------------------------------

    fn reading(&mut self) -> Reading {
        let r = (self.setup.reading)();
        if !matches!(r.phase, ReadingPhase::Done | ReadingPhase::Off) {
            self.was_reading = true;
        }
        r
    }

    /// The frame, exactly `h` lines.
    pub fn lines(&mut self, w: u16, h: u16) -> Vec<L> {
        let reading = self.reading();
        let g = Grid::chat(w);
        let h = usize::from(h);
        let status = self.status(g, &reading);
        match self.step.clone() {
            Step::Ways => self.ways(g, h, &reading, status),
            Step::Look => self.look(g, h, status),
            Step::Asking => self.local_step(g, h, None, status),
            Step::Local(found) => self.local_step(g, h, Some(&found), status),
            Step::Key(id) => self.key_step(g, h, &id, status),
            Step::Question(id) => self.question(g, h, &id, status),
            Step::Checking(id) => self.checking_step(g, h, &id, status),
            Step::Failed {
                id,
                kind,
                label,
                words,
                said,
            } => self.failed(g, h, &id, kind, label, &words, said.as_deref(), status),
            Step::Models { id, all, measured } => {
                self.models_lines(Grid::wide(w), h, &id, &all, measured, status)
            }
        }
    }

    fn status(&self, g: Grid, reading: &Reading) -> L {
        let mut left: Vec<Segment> = vec![(0, vec![styled("manual", Role::Ink)])];
        if let Some(words) = crate::AppState::reading_words(&self.setup.project, reading) {
            left.push((4, vec![styled(words, Role::Ink)]));
        }
        left.push((3, vec![styled("no model", Role::Quiet)]));
        chrome::status(g, left, vec![(0, vec![styled("hae", Role::Quiet)])])
    }

    /// The sentence of the first screen: true in every phase of the reading.
    fn about(&self, reading: &Reading) -> String {
        let project = visible(&self.setup.project);
        let lead = "hae learns this project: what is in it, what happened in it, and who did what.";
        match reading.phase {
            _ if !self.setup.knowledge => {
                format!("{lead} To talk about {project}, it needs a model.")
            }
            ReadingPhase::Done if self.was_reading => format!(
                "{lead} It has read {project}; that needed no model. To talk, it needs one."
            ),
            ReadingPhase::Done => {
                format!("{lead} It already knows {project}. To talk, it needs a model.")
            }
            _ => format!(
                "{lead} It is reading {project} now; that needs no model. To talk, it needs one."
            ),
        }
    }

    fn ways(&self, g: Grid, h: usize, reading: &Reading, status: L) -> Vec<L> {
        let mut b = vec![
            text_line("Haecceity", Role::Strong),
            text_line(
                &cut(
                    "hek-SEE-i-tee: the quality of being this one, and no other",
                    g.inner(),
                ),
                Role::Quiet,
            ),
            blank(),
        ];
        b.extend(lines_in(&self.about(reading), g.measure(), Role::Ink));
        b.push(blank());
        let shown = self.rows();
        let ready = shown.iter().filter(|r| r.ready).count();
        let dot = theme::glyph(theme::SEP);
        for (i, row) in shown.iter().enumerate() {
            if i == 0 && ready > 0 {
                b.push(text_line("Ready now", Role::Quiet));
            }
            if i == ready && ready > 0 {
                b.push(blank());
            }
            let n = (i + 1).to_string();
            let name = if row.id == CLAUDE {
                format!("{} {dot} experimental", row.label)
            } else {
                row.label.clone()
            };
            let role = if row.ready { Role::Ink } else { Role::Quiet };
            let cols = if g.narrow {
                vec![(n, Role::Strong), (name, Role::Ink)]
            } else {
                vec![
                    (n, Role::Strong),
                    (pad_to(&name, 28), Role::Ink),
                    (row.state.clone(), role),
                ]
            };
            b.push(list_row(g, i == self.sel, &cols, vec![]));
        }
        if shown.is_empty() {
            let text = format!("No provider is called {}.", quote(&self.filter));
            b.push(text_line(&cut(&text, g.inner()), Role::Quiet));
        }
        b.push(blank());
        let failing: Vec<&SetupCheck> = (self.setup.checks.iter())
            .filter(|c| c.level == SetupCheckLevel::Fail)
            .collect();
        for c in &failing {
            let mut text = format!("{}: {}.", visible(&c.what), visible(&c.detail));
            if let Some(fix) = &c.fix {
                text.push_str(&format!(" {}", visible(fix)));
            }
            b.extend(field(g, Mark::Fail, "check", &text));
        }
        if !failing.is_empty() {
            b.push(blank());
        }
        if !g.narrow {
            b.extend(lines_in(
                "Keys stay out of the project: in your environment, or in hae's own key file. \
                 /model changes this later.",
                g.measure(),
                Role::Quiet,
            ));
        }
        let hint = if self.filter.is_empty() {
            format!(
                "1-{} or type a name {dot} enter choose {dot} esc leave",
                shown.len().max(1)
            )
        } else {
            format!(
                "{} {dot} enter choose {dot} esc clear",
                visible(&self.filter)
            )
        };
        assemble(h, b, composer(g, &hint, shown.is_empty()), status)
    }

    fn look(&self, g: Grid, h: usize, status: L) -> Vec<L> {
        let mut b = head(g, "Look for a server on this machine?");
        b.push(blank());
        b.extend(lines_in(
            "hae asks the usual ports of Ollama (11434), LM Studio (1234), vLLM (8000) and \
             llama.cpp (8080) on localhost for their models: one second each, no key, nothing \
             else contacted. A server elsewhere is set in your config.",
            g.measure(),
            Role::Quiet,
        ));
        b.push(blank());
        b.extend(self.answer_rows(g));
        assemble(h, b, keys_hint(g), status)
    }

    fn local_step(&self, g: Grid, h: usize, found: Option<&[LocalServer]>, status: L) -> Vec<L> {
        let right = match found {
            None => "asking, one second each".to_owned(),
            Some([]) => "nothing answered".to_owned(),
            Some(f) => format!("{} of {} answered", f.len(), LOCALS.len()),
        };
        let mut b = vec![
            chrome::title(g, "This machine", vec![styled(right, Role::Quiet)]),
            blank(),
        ];
        let mut n = 0;
        for (id, name, addr) in LOCALS {
            let server = found.and_then(|f| f.iter().position(|s| s.provider == id));
            let (num, said, lit, addr) = match (found, server) {
                (None, _) => (
                    theme::glyph(theme::RUN).to_owned(),
                    "asking".into(),
                    false,
                    addr.to_owned(),
                ),
                (Some(f), Some(i)) => {
                    n += 1;
                    let s = &f[i];
                    let at = keys_origin_host(&s.base_url).unwrap_or_else(|| addr.to_owned());
                    (
                        n.to_string(),
                        format!("{} models", s.models.len()),
                        i == self.sel,
                        at,
                    )
                }
                (Some(_), None) => (" ".into(), "no answer".into(), false, addr.to_owned()),
            };
            let role = if server.is_some() {
                Role::Ink
            } else {
                Role::Quiet
            };
            let cols = if g.narrow {
                vec![(num, Role::Strong), (name.to_owned(), role), (said, role)]
            } else {
                vec![
                    (num, Role::Strong),
                    (pad_to(name, 12), role),
                    (pad_to(&addr, 18), Role::Quiet),
                    (said, role),
                ]
            };
            b.push(list_row(g, lit, &cols, vec![]));
        }
        b.push(blank());
        let dot = theme::glyph(theme::SEP);
        let (hint, lit) = match found {
            None => (format!("esc back {dot} nothing else is contacted"), true),
            Some([]) => {
                b.extend(lines_in(
                    &format!(
                        "Start one and look again, or set its address under \"providers\" in {}.",
                        self.setup.config_file
                    ),
                    g.measure(),
                    Role::Quiet,
                ));
                ("esc back".to_owned(), true)
            }
            Some(_) => (format!("enter its models {dot} esc back"), false),
        };
        assemble(h, b, composer(g, &hint, lit), status)
    }

    /// The key: `key  41 characters` (or `empty`), never a character of it.
    fn key_line(&self, lit: bool) -> L {
        let count = match &self.typed {
            Some(k) => match k.expose().chars().count() {
                1 => "1 character".to_owned(),
                n => format!("{n} characters"),
            },
            None if self.field.is_empty() => "empty".to_owned(),
            None => self.field.label(),
        };
        let mut v = lead_cell(lit);
        v.push(styled(pad_to("key", LABEL + 2), Role::Quiet));
        v.push(styled(count, Role::Ink));
        Line::from(v)
    }

    fn key_step(&self, g: Grid, h: usize, id: &str, status: L) -> Vec<L> {
        let p = self.provider(id);
        let mut b = head(g, &format!("A key for {}", self.label(id)));
        b.push(blank());
        if let Some(made) = p.and_then(|p| p.where_key.as_deref()) {
            b.extend(lines_in(&visible(made), g.measure(), Role::Ink));
            b.push(blank());
        }
        if self.paste_refused {
            b.extend(field(
                g,
                Mark::Fail,
                "paste",
                "that is not a key: it has line breaks",
            ));
            b.push(blank());
        }
        let wins = p
            .and_then(|p| p.key_vars.first())
            .map(|v| format!(" {}, when set, wins.", visible(v)))
            .unwrap_or_default();
        b.extend(lines_in(
            &format!(
                "Type or paste it; it is not shown. It is kept in {}, readable by you only.{wins}",
                self.setup.key_file
            ),
            g.measure(),
            Role::Quiet,
        ));
        b.push(blank());
        let dot = theme::glyph(theme::SEP);
        let input = vec![
            self.key_line(true),
            text_line(
                &cut(&format!("enter next {dot} esc back"), g.inner()),
                Role::Quiet,
            ),
        ];
        assemble(h, b, input, status)
    }

    fn question(&self, g: Grid, h: usize, id: &str, status: L) -> Vec<L> {
        let typed = self.typed.is_some();
        let mut b = if id == CLAUDE {
            let mut b = vec![text_line(
                "Check the claude program's sign-in?",
                Role::Strong,
            )];
            b.push(blank());
            b.extend(lines_in(
                "This starts claude once, to ask whether it is signed in. No prompt is sent.",
                g.measure(),
                Role::Quiet,
            ));
            b
        } else {
            let host = match self.host_note(id) {
                Some(note) => format!("{} ({note})", self.host(id)),
                None => self.host(id),
            };
            let mut b = head(g, &format!("Check this key with {host}?"));
            b.push(blank());
            b.extend(lines_in(
                "It asks for the model list; no prompt is sent.",
                g.measure(),
                Role::Quiet,
            ));
            b
        };
        let label = self.label(id);
        let other = self.typed.as_ref().and_then(|k| {
            PREFIXES
                .iter()
                .find(|(pre, name)| k.expose().starts_with(pre) && *name != label)
        });
        if let Some((_, other)) = other {
            b.push(blank());
            b.extend(field(
                g,
                Mark::Wait,
                "looks",
                &format!("this looks like a key of {other}, not of {label}"),
            ));
        }
        b.push(blank());
        if typed {
            b.push(self.key_line(false));
            b.push(blank());
        } else if let Some(row) = self
            .all_rows()
            .into_iter()
            .find(|r| r.id == id && r.takes_key)
        {
            b.extend(field(g, Mark::None, "key", &row.state));
            b.push(blank());
        }
        b.extend(self.answer_rows(g));
        let dot = theme::glyph(theme::SEP);
        let hint = if typed {
            format!("{} {dot} enter {dot} esc back", theme::glyph(ARROWS))
        } else {
            format!(
                "{} {dot} enter {dot} s skip the check {dot} esc back",
                theme::glyph(ARROWS)
            )
        };
        assemble(h, b, composer(g, &hint, false), status)
    }

    fn checking_step(&self, g: Grid, h: usize, id: &str, status: L) -> Vec<L> {
        let host = self.host(id);
        let mut b = if id == CLAUDE {
            vec![text_line(
                "Check the claude program's sign-in?",
                Role::Strong,
            )]
        } else {
            head(g, &format!("Check this key with {host}?"))
        };
        b.push(blank());
        let secs = self
            .pending
            .as_ref()
            .map_or(0, |(_, t)| t.elapsed().as_secs());
        let who = if id == CLAUDE {
            "claude".to_owned()
        } else {
            host
        };
        b.extend(field(
            g,
            Mark::Run,
            "check",
            &if theme::reader() {
                format!("asking {who}")
            } else {
                format!("asking {who} {}s", secs.max(1))
            },
        ));
        b.push(blank());
        if self.typed.is_some() {
            b.extend(lines_in(
                "A typed key is saved only if this answers.",
                g.measure(),
                Role::Quiet,
            ));
        }
        assemble(h, b, composer(g, "esc stop waiting", true), status)
    }

    #[allow(clippy::too_many_arguments)]
    fn failed(
        &self,
        g: Grid,
        h: usize,
        id: &str,
        kind: Option<SetupErrorKind>,
        label: &'static str,
        words: &str,
        said: Option<&str>,
        status: L,
    ) -> Vec<L> {
        let who = if id == CLAUDE {
            "The Claude plan".to_owned()
        } else {
            self.label(id)
        };
        let title = if kind.is_none() {
            format!("The key for {who} was not saved")
        } else {
            format!("{who} did not answer yes")
        };
        let mut b = head(g, &title);
        b.push(blank());
        b.extend(field(g, Mark::Fail, label, words));
        if let Some(m) = said {
            b.extend(chrome::quoted(g, None, "it said", m, false));
        }
        b.push(blank());
        if self.typed.is_some() {
            b.push(self.key_line(false));
            b.push(blank());
        }
        let after = if self.may_save(kind) {
            "Nothing was saved. Save anyway keeps the key without a check."
        } else {
            "Nothing was saved."
        };
        b.extend(lines_in(after, g.measure(), Role::Quiet));
        b.push(blank());
        b.extend(self.answer_rows(g));
        assemble(h, b, keys_hint(g), status)
    }

    fn models_lines(
        &self,
        g: Grid,
        h: usize,
        id: &str,
        all: &[String],
        measured: usize,
        status: L,
    ) -> Vec<L> {
        let gn = Grid {
            w: g.w.min(chrome::PAGE),
            ..g
        };
        let dot = theme::glyph(theme::SEP);
        let right = if self.filter.is_empty() {
            format!("{} models", all.len())
        } else {
            format!(
                "{} of {} {dot} {}",
                self.models().len(),
                all.len(),
                visible(&self.filter)
            )
        };
        let mut top = Vec::new();
        if let Some((attn, label, text)) = &self.note {
            let m = if *attn { Mark::Wait } else { Mark::None };
            top.extend(field(gn, m, label, text));
            top.push(blank());
        }
        let mut tail = vec![blank()];
        match &self.refused {
            Some(why) => tail.extend(field(gn, Mark::Fail, "unsaved", why)),
            None => tail.extend(lines_in(
                &format!(
                    "Any model id is accepted. Enter saves it as \"model\" in {}.",
                    self.setup.config_file
                ),
                g.measure(),
                Role::Quiet,
            )),
        }
        let choices = self.choices();
        // the measured group, a rule, the rest; the list pages around the selection
        let rule_at = (self.filter.is_empty() && measured > 0 && measured < choices.len())
            .then_some(measured);
        let room = h
            .saturating_sub(2 + top.len() + tail.len() + 3 + usize::from(rule_at.is_some()))
            .max(1);
        let start = (self.sel.saturating_sub(room.saturating_sub(1)))
            .min(choices.len().saturating_sub(room));
        let mut body = top;
        for (i, m) in choices.iter().enumerate().skip(start).take(room) {
            if Some(i) == rule_at && i > start {
                let rule = theme::glyph(theme::RULE).repeat(g.inner().min(24));
                body.push(text_line(&rule, Role::Quiet));
            }
            let (text, tag) = match m.strip_prefix('\u{0}') {
                Some(typed) => (format!("use {}", quote(typed)), "not in the list"),
                None if i < measured => (m.clone(), "measured"),
                None => (m.clone(), ""),
            };
            let mut right = if g.narrow {
                vec![]
            } else {
                vec![styled(tag, Role::Quiet)]
            };
            if i + 1 == start + room && choices.len() > start + room {
                let more = format!(
                    "{} {} more",
                    theme::glyph(theme::DOWN),
                    choices.len() - start - room
                );
                right = vec![styled(more, Role::Quiet)];
            }
            body.push(list_row(g, i == self.sel, &[(text, Role::Ink)], right));
        }
        body.extend(tail);
        let has_rows = !choices.is_empty();
        let hint = if has_rows {
            format!(
                "type to filter, or an id {dot} {} {dot} enter use it {dot} esc back",
                theme::glyph(ARROWS)
            )
        } else {
            format!("type a model id {dot} esc back")
        };
        let label = self.label(id);
        chrome::place(
            h,
            chrome::title(g, &label, vec![styled(right, Role::Quiet)]),
            body,
            composer(g, &hint, !has_rows),
            status,
        )
    }

    fn answer_rows(&self, g: Grid) -> Vec<L> {
        (self.answers().iter().enumerate())
            .map(|(i, a)| list_row(g, i == self.sel, &[((*a).to_owned(), Role::Ink)], vec![]))
            .collect()
    }
}

/// `http://localhost:11434/v1` → `localhost:11434`.
fn keys_origin_host(base_url: &str) -> Option<String> {
    hae_config::keys::origin(base_url).map(|o| visible(host_part(&o)))
}

fn blank() -> L {
    Line::default()
}

fn text_line(text: &str, role: Role) -> L {
    Line::from(vec![pad(MARGIN), styled(text.to_owned(), role)])
}

fn lines_in(text: &str, w: usize, role: Role) -> Vec<L> {
    wrap(text, w)
        .into_iter()
        .map(|l| text_line(&l, role))
        .collect()
}

/// A heading that wraps (a host name can be long; nothing is cut at 40 columns).
fn head(g: Grid, text: &str) -> Vec<L> {
    lines_in(text, g.inner(), Role::Strong)
}

fn quote(text: &str) -> String {
    let ascii = theme::glyph(theme::SEP) == "-";
    let (l, r) = if ascii {
        ("\"", "\"")
    } else {
        ("\u{201c}", "\u{201d}")
    };
    format!("{l}{}{r}", visible(text))
}

fn lead_cell(lit: bool) -> Vec<Span<'static>> {
    if lit {
        vec![styled(theme::glyph(FOCUS), Role::Strong), pad(1)]
    } else {
        vec![pad(MARGIN)]
    }
}

fn mark(m: Mark) -> Span<'static> {
    match m {
        Mark::None => pad(1),
        Mark::Wait => styled(theme::glyph(theme::WAIT), Role::Attn),
        Mark::Fail => styled(theme::glyph(theme::FAIL), Role::Fail),
        Mark::Run => styled(theme::glyph(theme::RUN), Role::Quiet),
    }
}

/// An engine line of a form: the mark, the label in the label column, the value at the value
/// column, wrapped at words. Narrow: the label above, the value under it at column 6.
fn field(g: Grid, m: Mark, label: &str, text: &str) -> Vec<L> {
    let lab = vec![
        pad(MARGIN),
        mark(m),
        pad(1),
        styled(pad_to(label, LABEL), Role::Quiet),
    ];
    if g.narrow {
        let mut out = vec![Line::from(lab)];
        for l in wrap(text, g.w.saturating_sub(2 * MARGIN + 4)) {
            out.push(Line::from(vec![pad(MARGIN + 4), styled(l, Role::Ink)]));
        }
        return out;
    }
    let mut out = Vec::new();
    for (i, l) in wrap(text, g.w.saturating_sub(g.vcol() + MARGIN))
        .into_iter()
        .enumerate()
    {
        let mut spans = if i == 0 {
            lab.clone()
        } else {
            vec![pad(g.vcol())]
        };
        spans.push(styled(l, Role::Ink));
        out.push(Line::from(spans));
    }
    out
}

/// A row of a list: the lit cell on the selected one, columns two apart, the last one cut to
/// the frame (names only: what runs is never in a list).
fn list_row(g: Grid, lit: bool, cols: &[(String, Role)], right: Vec<Span<'static>>) -> L {
    let mut spans = lead_cell(lit);
    for (i, (t, r)) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(pad(2));
        }
        let r = if lit && i == 0 { Role::Strong } else { *r };
        let room = g.w.saturating_sub(chrome::width(&spans) + MARGIN);
        if room == 0 {
            break;
        }
        let t = if i + 1 == cols.len() || t.width() > room {
            cut(t.trim_end(), room)
        } else {
            t.clone()
        };
        spans.push(styled(t, r));
    }
    lr(spans, right, g.w)
}

/// The row where the keys go: the lit cell when nothing else on the screen holds it.
fn composer(g: Grid, hint: &str, lit: bool) -> Vec<L> {
    let mut spans = lead_cell(lit);
    spans.push(styled(cut(hint, g.inner()), Role::Quiet));
    vec![Line::from(spans)]
}

fn keys_hint(g: Grid) -> Vec<L> {
    let dot = theme::glyph(theme::SEP);
    composer(
        g,
        &format!("{} {dot} enter {dot} esc back", theme::glyph(ARROWS)),
        false,
    )
}

/// The body sits on the row where the keys go, like the chat; exactly `h` lines.
fn assemble(h: usize, mut body: Vec<L>, input: Vec<L>, status: L) -> Vec<L> {
    let mut bottom = vec![blank()];
    bottom.extend(input);
    bottom.push(status);
    let room = h.saturating_sub(bottom.len());
    if body.len() > room {
        body.drain(..body.len() - room);
    }
    let mut out = vec![blank(); room - body.len()];
    out.extend(body);
    out.extend(bottom);
    out.truncate(h);
    out
}

/// Leaves the terminal as it found it: bracketed paste off, the alternate screen left, the
/// title back, raw mode off. Also on an error and (with the panic hook) on a panic.
struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        restore();
    }
}

fn restore() {
    let mut out = stdout();
    let _ = execute!(
        out,
        event::DisableBracketedPaste,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    );
    let _ = io::Write::write_all(&mut out, crate::TITLE_POP.as_bytes());
    let _ = disable_raw_mode();
}

/// Draw the set-up until the person starts (the model it saved) or leaves. The terminal is
/// restored before it returns, also on an error or a panic.
pub fn first_run(setup: Setup, config: &hae_config::TuiConfig) -> io::Result<End> {
    let var = |k: &str| std::env::var_os(k).map(|v| v.to_string_lossy().into_owned());
    theme::set(theme::detect(config, &var));
    crate::install_panic_hook(restore);
    let title = format!(
        "{} {} hae",
        visible(&setup.project),
        theme::glyph(theme::SEP)
    );
    enable_raw_mode()?;
    let _guard = Guard;
    let mut out = stdout();
    io::Write::write_all(&mut out, crate::TITLE_PUSH.as_bytes())?;
    execute!(out, EnterAlternateScreen, SetTitle(title))?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let mut screen = Screen::new(setup);
    let mut paste = false;
    loop {
        // bracketed paste only while the key field has the keys (§5.9 "Paste in the terminal")
        if screen.in_field() != paste {
            paste = screen.in_field();
            if paste {
                execute!(stdout(), event::EnableBracketedPaste)?;
            } else {
                execute!(stdout(), event::DisableBracketedPaste)?;
            }
        }
        terminal.draw(|f| {
            let area = f.area();
            f.render_widget(Paragraph::new(screen.lines(area.width, area.height)), area);
        })?;
        if event::poll(Duration::from_millis(100))? {
            let end = match event::read()? {
                Event::Key(k) => screen.key(k, Instant::now()),
                Event::Paste(text) => {
                    screen.paste(&text, Instant::now());
                    None
                }
                _ => None,
            };
            if let Some(end) = end {
                return Ok(end);
            }
        }
        screen.poll(false);
    }
}

#[cfg(test)]
#[path = "first_run_tests.rs"]
mod tests;
