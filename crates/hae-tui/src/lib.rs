//! Full-screen terminal UI.
//!
//! The TUI is a pure client of the engine: it renders `AgentEvent`s and sends `Op`s, and never
//! awaits network or tool I/O itself. Rendering state lives in [`AppState`], which can be
//! driven and snapshot-tested without a terminal (ratatui `TestBackend`).

mod app;
mod ask;
mod attach;
mod chats;
mod chrome;
mod commands;
mod diff;
mod first_run;
mod keymap;
mod map;
mod markdown;
#[cfg(test)]
mod person_task_tests;
mod places;
mod render;
mod resume;
mod rewind;
pub mod secret;
#[cfg(test)]
mod subagent_tests;
mod team;
#[cfg(test)]
mod tests;
mod theme;
mod transcript;
mod trust;

use std::io::{self, stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, EventStream, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use crossterm::{cursor, execute};
use futures::StreamExt;
use hae_config::TuiConfig;
use hae_protocol::{AgentEvent, Op};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

pub use app::{AppState, CommandInfo, ModelChoice, Project};
pub use commands::builtin_commands;
pub use first_run::{End as SetupEnd, Setup, first_run};
pub use render::{trust_lines, visible};

const TICK: Duration = Duration::from_millis(30);

/// Run until the user quits or `events` closes. Enters the alternate screen (restored on exit
/// and on panic), enables bracketed paste, focus reports and (with `tui.mouse`) mouse capture,
/// and must not write to stdout/stderr otherwise.
pub async fn run(
    config: TuiConfig,
    ops: mpsc::Sender<Op>,
    events: mpsc::Receiver<AgentEvent>,
) -> io::Result<()> {
    run_with_state(AppState::new(config), ops, events).await
}

/// [`run`] with a prepared state, e.g. after [`AppState::set_agents`] with the configured
/// primary agents.
pub async fn run_with_state(
    mut state: AppState,
    ops: mpsc::Sender<Op>,
    events: mpsc::Receiver<AgentEvent>,
) -> io::Result<()> {
    // TD0: the look is fixed once, from the config and the environment (§3.3, §3.4)
    let var = |k: &str| std::env::var_os(k).map(|v| v.to_string_lossy().into_owned());
    theme::set(theme::detect(&state.config, &var));
    // the agent's thinking is not read out before each answer; ctrl+o shows it
    state.show_thinking &= !theme::reader();
    state.pbcopy =
        cfg!(target_os = "macos") && var("TERM_PROGRAM").is_some_and(|t| t == "Apple_Terminal");
    install_panic_hook(restore_terminal);
    let result = match init_terminal(state.mouse, &state.title()) {
        Ok(mut terminal) => event_loop(&mut terminal, state, ops, events).await,
        Err(e) => Err(e),
    };
    restore_terminal();
    result
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    mut state: AppState,
    ops: mpsc::Sender<Op>,
    mut events: mpsc::Receiver<AgentEvent>,
) -> io::Result<()> {
    let mut input = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            term = input.next() => {
                let op = match term {
                    Some(Ok(Event::Key(key))) => state.handle_key(key),
                    Some(Ok(Event::Paste(text))) => {
                        state.handle_paste(&text);
                        None
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        state.handle_mouse(mouse);
                        None
                    }
                    Some(Ok(Event::FocusGained | Event::FocusLost)) => {
                        state.handle_focus();
                        None
                    }
                    Some(Ok(Event::Resize(..))) => {
                        state.dirty = true;
                        None
                    }
                    Some(Err(e)) => return Err(e),
                    None => return Ok(()),
                };
                if let Some(sequence) = state.to_terminal.take() {
                    let mut out = stdout();
                    io::Write::write_all(&mut out, sequence.as_bytes())?;
                    io::Write::flush(&mut out)?;
                }
                if let Some(op) = op
                    && ops.send(op).await.is_err()
                {
                    return Err(engine_stopped(&state)); // engine gone
                }
                if state.should_quit() {
                    return Ok(());
                }
            }
            event = events.recv() => match event {
                Some(event) => state.apply(&event),
                // a quit returns before this: the engine only closes `events` on its own
                None => return Err(engine_stopped(&state)),
            },
            _ = tick.tick() => {
                // the retry countdown and the turn's seconds change without any event
                state.tick();
                // TD5: a reject whose undo ran out, the map's follow-ups and its glimpse
                if let Some(op) = state.due_op()
                    && ops.send(op).await.is_err()
                {
                    return Err(engine_stopped(&state));
                }
                if state.dirty || (state.retry.is_some() && !theme::reader()) {
                    terminal.draw(|frame| state.render(frame))?;
                }
            }
        }
    }
}

/// The engine stopped without the user quitting; the error is printed once the terminal is restored.
fn engine_stopped(state: &AppState) -> io::Error {
    io::Error::other(
        state
            .last_error
            .clone()
            .unwrap_or_else(|| "engine stopped".into()),
    )
}

static KEYBOARD_FLAGS: AtomicBool = AtomicBool::new(false);

fn init_terminal(mouse: bool, title: &str) -> io::Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode()?;
    // §2: the terminal's title names the project first; the old title is pushed (xterm's
    // title stack, ignored where unsupported) and popped on exit
    let mut out = stdout();
    io::Write::write_all(&mut out, TITLE_PUSH.as_bytes())?;
    execute!(out, SetTitle(title))?;
    // focus reports: coming back to the terminal counts as a key event (T35-005)
    execute!(
        stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    // the wheel scrolls the transcript; selecting text then takes the terminal's bypass modifier
    if mouse {
        execute!(stdout(), EnableMouseCapture)?;
    }
    // lets terminals that support it report shift+enter distinctly from enter
    if supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        KEYBOARD_FLAGS.store(true, Ordering::SeqCst);
    }
    Terminal::new(CrosstermBackend::new(stdout()))
}

/// Best effort: also runs from the panic hook, so it must not fail or panic.
fn restore_terminal() {
    if KEYBOARD_FLAGS.swap(false, Ordering::SeqCst) {
        let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = restore_modes(&mut stdout());
    let _ = disable_raw_mode();
}

const TITLE_PUSH: &str = "\x1b[22;0t";
const TITLE_POP: &str = "\x1b[23;0t";

/// Undo `init_terminal`'s modes; disabling mouse capture that was never enabled is harmless.
fn restore_modes(out: &mut impl io::Write) -> io::Result<()> {
    execute!(
        out,
        DisableMouseCapture,
        DisableFocusChange,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        cursor::Show
    )?;
    out.write_all(TITLE_POP.as_bytes())
}

/// Restore the terminal before the previous hook prints the panic, so the message is readable.
fn install_panic_hook(restore: fn()) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
}
