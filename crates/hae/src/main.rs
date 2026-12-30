//! `hae` — Haecceity entry point.
//!
//! - `hae [--model M] [--agent A] [--continue | --session ID] [--permission-mode M | --yolo]` —
//!   TUI, starting in `--yolo` > `--permission-mode` > `tui.permission_mode` > `manual`. `--yolo`
//!   is refused (exit 2) as root without `IS_SANDBOX=1` and outside a git repository.
//! - `hae run [--format text|json] [--auto] "<prompt>"` — headless: one turn, events to stdout
//!   (JSON lines with `--format json`), used for evals. Without `--auto` every `ask` is refused
//!   with feedback and the turn goes on (T103-002); with it every `ask` is answered `Once`, except
//!   a doom-loop ask on a call that failed twice. A doom-loop ask is refused with feedback; the
//!   5th such refusal of one call ends the turn (`PermissionRejected`, exit code [`DOOM_EXIT`]);
//!   and except a forced ask (the trust store, a config
//!   file, a `.env` read, `bound_file`, an all-projects search, the memory, knowledge and team
//!   folders: `hae_core::responder::unattended`, T47-001), which is rejected. `allow`/`deny`
//!   rules from the config always apply. A trust ask (`project_code`, `mcp_project_server`: code a project config defines) is
//!   rejected even with `--auto` (T24-001). `--check CMD` declares the turn's check
//!   (`verify.command`, CLI layer); exit code [`CHECK_EXIT`] when it fails. Starts in
//!   `--permission-mode` or `auto`; in plan mode (also `--agent plan`) every ask is
//!   rejected with feedback (with `--auto`, reading outside the project is approved, nothing else),
//!   and `exit_plan` and `ask_user` end the turn, the plan or the question printed on stdout. The hidden `--questions` (A2, to measure the model) offers
//!   `ask_user` outside plan mode and answers it "nobody can answer", the question on stderr.
//! - `hae doctor` — checks the setup without needing a key (config, data directories, the
//!   main provider's key by name, its model list, git, the web bundle); exit 0 or 1.
//! - `hae models` — `GET /models` filtered to supported Nemotron ids.
//! - `hae learn` — per-model report of the failure ledger (`<state_dir>/learn/ledger.jsonl`);
//!   needs no config or API key.
//! - `hae trace show SESSION` — a trace file (`<data_dir>/traces/<id>.jsonl`) as a table;
//!   `hae trace replay FILE… [--json]` — the verdict of each turn recomputed from a trace file or
//!   a `--format json` event stream. Both need no config or API key.
//! - `hae extensions` — the agents, commands, skills, hooks, plugins and LSP servers found
//!   (built-in, JSONC, markdown files, `SKILL.md` folders, plugin directories) with their source
//!   and status, then `learned.md` and the config warnings; needs no API key.
//! - `hae trust list [--json]` — the remembered trust approvals of this project
//!   (`<state_dir>/trust/`), read-only: no command approves, forgets or writes one.
//! - `hae app` — opens this folder in the desktop app (`app_cmd.rs`) and gives the prompt back.
//! - `hae knowledge build|status|open <name>|find <text> [--json]` — the project's knowledge
//!   store (`<data_dir>/knowledge/`): build it from the files, git and memory, or read it; needs no
//!   API key and never calls a model.
//!
//! Startup: init file logging (`<state_dir>/log`, never stderr in TUI mode) → `hae_config::load`
//! → `ApiKey::resolve` → `NvidiaProvider::new` → `ToolRegistry::with_builtins`
//! → `hae_core::spawn_with_mode` → `hae_tui::run_with_state` (or the headless printer).

use std::io::Write;
use std::process::ExitCode;
use std::sync::{LazyLock, Mutex};
#[cfg(unix)]
use std::task::Poll;
use std::time::Duration;

use anyhow::{Context, Result};
mod app_cmd;
mod doctor_cmd;
mod forge_cmd;
mod key_cmd;
mod knowledge_cmd;
#[cfg(unix)]
mod launch;
mod mcp_cmd;
mod setup_cmd;
mod team_cmd;
mod update_cmd;
mod web_cmd;

use clap::{Parser, Subcommand, ValueEnum};
use hae_config::DEFAULT_MODEL;
use hae_core::EngineHandle;
use hae_protocol::commands::{self as cmd, Class, CommandDef, Run};
use hae_protocol::{AgentEvent, Evidence, ExitStatus, Op, PermissionMode, TurnEnd, keys};
use hae_tui::visible;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// Exit code of a headless turn ended by the doom stop (1 is a failed turn, 2 a usage error).
const DOOM_EXIT: u8 = 3;
/// Exit code of `hae run` when the declared check (`verify.command` or `--check`) did not pass,
/// or under `verify.strict` the verdict is `failing`, `unchecked` or `no_change`.
const CHECK_EXIT: u8 = 4;

const LICENCE_LINE: &str =
    "Copyright (c) 2026 rpribau. MIT licence; there is NO WARRANTY (see LICENSE).";

/// `hae --version`: the crate version, then the versions of the contracts other programs and
/// files depend on, and the licence (`hae -V` prints the first line only).
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{}\n{}\n{}\n{LICENCE_LINE}",
        env!("CARGO_PKG_VERSION"),
        hae_core::commands::version_lines(),
        web_version_line()
    ) + &update_line()
});

/// UPDATE.md §8: the last line of `hae --version` when a newer version is known, from the stamp. This text is made at every
/// start of every command, which must not read the stamp for it.
fn update_line() -> String {
    if !std::env::args_os().any(|a| a == "--version") {
        return String::new();
    }
    let on = || {
        std::env::current_dir()
            .ok()
            .and_then(|cwd| hae_host::load_config(cwd, None, None, None).ok())
            .is_some_and(|(_, loaded)| loaded.config.update.check)
    };
    hae_config::state_dir()
        .and_then(|state| hae_host::update::version_line(&state, on))
        .map_or_else(String::new, |line| format!("\n{line}"))
}

/// `web UI <first 12 of the bundle's sources_sha256> (alpha), wire N` (UI.md §7).
fn web_version_line() -> String {
    format!(
        "web UI {} (alpha), wire {}",
        hae_serve::http::web_ui(),
        hae_protocol::wire::WIRE_VERSION
    )
}

#[derive(Parser)]
#[command(
    name = "hae",
    version,
    long_version = LONG_VERSION.as_str(),
    about = "Haecceity, an agent harness"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Model id (overrides `model` from the config).
    #[arg(long, global = true)]
    model: Option<String>,
    /// Primary agent to start with (overrides `default_agent`).
    #[arg(long, global = true)]
    agent: Option<String>,
    /// Resume the most recently updated session.
    #[arg(
        long = "continue",
        short = 'c',
        global = true,
        conflicts_with = "session"
    )]
    continue_session: bool,
    /// Resume the session with this id.
    #[arg(long, global = true)]
    session: Option<String>,
    /// Start permission mode: manual (edits and commands ask), accept-edits, plan (read-only,
    /// ends with a plan to approve) or auto (only hae's guards ask). Default: `tui.permission_mode`
    /// or manual in the TUI and `hae serve`, auto for `hae run`.
    #[arg(long, global = true, value_enum, value_name = "MODE")]
    permission_mode: Option<ModeArg>,
    /// TUI only: start in yolo (asks nothing except project code, hae's config files and
    /// repeated failing calls). Refused as root without IS_SANDBOX=1 and outside a git repository.
    #[arg(long, conflicts_with = "permission_mode")]
    yolo: bool,
}

/// The modes `--permission-mode` accepts; yolo only comes from `--yolo`.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ModeArg {
    Manual,
    AcceptEdits,
    Plan,
    Auto,
}

impl From<ModeArg> for PermissionMode {
    fn from(mode: ModeArg) -> Self {
        match mode {
            ModeArg::Manual => Self::Manual,
            ModeArg::AcceptEdits => Self::AcceptEdits,
            ModeArg::Plan => Self::Plan,
            ModeArg::Auto => Self::Auto,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Run one turn headless and print the events to stdout.
    #[command(
        after_help = "Exit status:\n  0  the turn finished (completed, interrupted or max steps), or a plan run ended with its plan or its question\n  \
                            1  the turn failed or could not start (a file or command it needs is not approved), or the engine stopped without finishing it, or the turn ended with no answer and no tool call after its reminders\n  \
                            2  invalid command line\n  \
                            3  the run stopped a turn that got nowhere: one repeated call refused 5 times, or 30 requests refused in a row\n  \
                            4  the declared check (verify.command or --check) failed, or with verify.strict the verdict is failing, unchecked or no_change"
    )]
    Run {
        #[arg(long, value_enum, default_value_t = Format::Text)]
        format: Format,
        /// Answer every permission `ask` with "once" (default: refuse it, tell the model, and go on).
        /// In plan mode this allows reading outside the project and nothing else. `deny` rules still apply;
        /// asks to run code a project config defines, and forced asks (the trust store, config
        /// files, `.env` reads, Haecceity's memory, knowledge and team folders), are still rejected.
        #[arg(long)]
        auto: bool,
        /// Offer `ask_user` outside plan mode and answer each question with "nobody can answer,
        /// assume and continue". Only to measure the model with the tool offered (A4), so hidden.
        #[arg(long, hide = true)]
        questions: bool,
        /// The turn's declared check: run with `sh -c` in the project root when the turn ends
        /// (sets `verify.command`, and `verify.report` on); exit 0 is `verified`, anything else
        /// `failing` and exit 4.
        #[arg(long, value_name = "CMD")]
        check: Option<String>,
        /// The prompt (several words are joined with spaces).
        #[arg(required = true, num_args = 1..)]
        prompt: Vec<String>,
    },
    /// Check the setup without needing a key: the config is found and valid, the data and state
    /// directories are writable, the main model's provider has a key (by variable name, never the
    /// value), its model list answers, git is on PATH, the web UI is embedded. Exit 0 when nothing
    /// failed, 1 otherwise.
    Doctor,
    /// List the chat models a provider offers, as model references.
    Models {
        /// Provider id (default: the provider of your model): a built-in or a `providers` key.
        #[arg(long)]
        provider: Option<String>,
    },
    /// List the agents, commands, skills, hooks, plugins and LSP servers found (built-in, config
    /// files, markdown files, `SKILL.md` folders, plugin directories), where each comes from and its
    /// status, then `learned.md` and the config warnings. Needs no API key.
    Extensions,
    /// List the slash commands: built-in (where each runs), then the custom ones from the config
    /// (marked `project` when a project file defines them). Needs no API key.
    Commands {
        /// Print the catalog as JSON (one object per command), for a front end.
        #[arg(long)]
        json: bool,
    },
    /// Report the failure ledger: per model, how turns ended, reminders, tool errors, unknown
    /// tools, rate-limit backoff. Counts only, read from the local ledger.
    Learn {
        /// Only turns from the last N days.
        #[arg(long, default_value_t = 30)]
        days: u64,
        /// Only TUI turns, only headless (`hae run`) turns, or both.
        #[arg(long, value_enum, default_value_t = LearnMode::All)]
        mode: LearnMode,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Install, list, inspect, check, update, uninstall and search skills in the store
    /// (`<data_dir>/skills-hub`). Network only for the commands that fetch, HTTPS only.
    /// Installed skills are not offered to the model until they are approved.
    Skills {
        #[command(subcommand)]
        command: hae_skills::SkillsCommand,
    },
    /// Read evidence traces: show one as a table, or recompute the verdict of each turn from a
    /// trace file or a `--format json` event stream. Needs no config or API key.
    Trace {
        #[command(subcommand)]
        command: TraceCommand,
    },
    /// Read the remembered trust approvals of this project. Read-only: approve or forget an item
    /// in the TUI's trust screen.
    Trust {
        #[command(subcommand)]
        command: TrustCommand,
    },
    /// Build or read the project's knowledge store (files, symbols, documents, commits, past
    /// sessions; deterministic, no model). Needs no API key.
    Knowledge {
        #[command(subcommand)]
        command: knowledge_cmd::KnowledgeCommand,
    },
    /// Join, sync and publish to the team knowledge repository; the ontology, directives and
    /// the roster (docs/TEAM.md). Never calls a model; reads the forge (signing keys, issues and
    /// pull requests) when you are signed in to it.
    #[command(after_help = "To see what the team holds (no model is called):\n  \
        hae run \"/team\"          your role, the directives, what waits\n  \
        hae run \"/ontology\"      the concepts and their proposals\n  \
        hae run \"/kanban --all\"  the cards of every repository\n\
        The people of the roster: Team in the web UI (hae serve).")]
    Team {
        #[command(subcommand)]
        command: team_cmd::TeamCommand,
    },
    /// Sign in to a forge (GitHub or a Gitea) for the team layer: issues and pull requests on the
    /// board, roles and signing keys, `/card close|comment`, and the team clone's https pushes.
    Forge {
        #[command(subcommand)]
        command: forge_cmd::ForgeCommand,
    },
    /// Add, list, inspect, probe, remove, enable or disable MCP servers. `add` writes only
    /// `<config_dir>/mcp.json` (your `hae.jsonc` is never rewritten); secrets as
    /// `{env:NAME}`. Needs no API key.
    Mcp {
        #[command(subcommand)]
        command: mcp_cmd::McpCommand,
    },
    /// Save, list or remove a model provider's key in the key file
    /// (`<data_dir>/model-keys/keys.json`, 0600). The config and the environment still win over
    /// it. A key is never an argument: `set` asks for it, or reads one line of stdin.
    Key {
        #[command(subcommand)]
        command: key_cmd::KeyCommand,
    },
    /// The web UI (alpha) and the wire on 127.0.0.1 only: prints a link to pair your browser
    /// once (`p` then Enter for a new one); Ctrl+C stops and saves every session. `--stdio`
    /// speaks the wire on stdin/stdout instead (for scripts; never decides trust).
    Serve {
        /// Port on 127.0.0.1 (0: any free one). By default the first free of 29760 to 29775,
        /// which the commands the agent runs cannot connect to.
        #[arg(long)]
        port: Option<u16>,
        /// Open the pairing link in the default browser.
        #[arg(long)]
        open: bool,
        /// Speak the wire on stdin/stdout: no web UI, no pairing.
        #[arg(long, conflicts_with_all = ["open", "port"])]
        stdio: bool,
        /// Internal: the engine of the desktop app, which starts it with one socket pair as its
        /// input and output (DESKTOP-APP.md §3).
        #[arg(long, hide = true, conflicts_with_all = ["open", "port", "stdio"])]
        app: bool,
        /// Internal: the engine of the chats with no folder (SIDEBAR.md §3.1).
        #[arg(long, hide = true, requires = "app")]
        no_project: bool,
        /// Internal: the engine of a project whose folder is not there: its chats are read (§5.4).
        #[arg(long, hide = true, requires = "app", conflicts_with = "no_project")]
        gone: Option<std::path::PathBuf>,
        /// Internal: the version of the program that carries several pages to this engine, whose lines
        /// are numbered then (SIDEBAR.md §2.3).
        #[arg(long, hide = true, requires = "app", value_name = "VERSION")]
        parent: Option<String>,
        /// Internal: it tells that program when nothing lives here (D7).
        #[arg(long, hide = true, requires = "parent")]
        sleeps: bool,
        /// Internal: that program is a `hae serve`, whose pages come in at this port (§2.3).
        #[arg(long, hide = true, requires = "parent", value_name = "PORT")]
        behind: Option<u16>,
        /// Allow yolo mode, with the TUI's refusals (root, a git repository).
        #[arg(long)]
        yolo: bool,
        /// Live sessions at most.
        #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=16))]
        max_sessions: u32,
    },
    /// Update Haecceity to the newest release: runs that release's own installer, which verifies the
    /// download, for the folder this program is in. Nothing that runs is stopped.
    Update {
        /// Only say whether a newer version is out.
        #[arg(long)]
        check: bool,
    },
    /// Open this folder's project in the desktop app, and give the prompt back.
    App,
    /// Internal: extract a PDF's text from stdin in this child process (web engine [A16]).
    #[command(name = "__pdf-extract", hide = true)]
    PdfExtract,
    /// Speak the Agent Client Protocol on stdin/stdout, so an editor that supports it (Zed and
    /// others) is the front end; the editor starts it in the project folder. Never decides
    /// trust: approve project items in `hae` or `hae serve`. No `--yolo`.
    Acp,
    /// The web engine with no model (docs/WEB.md): search, fetch a page, list or check the sources,
    /// read the request log, the local index, run the opt-in crawler. Needs no API key.
    Web {
        #[command(subcommand)]
        command: web_cmd::WebCommand,
    },
    /// The guided set-up on a terminal (it also opens by itself when the main model has no key):
    /// choose a provider, give it a key (masked; saved in the key file), check it, choose a
    /// model; then the session opens. Not on a terminal: use `hae key set`.
    Setup,
}

#[derive(Subcommand)]
enum TrustCommand {
    /// Print each remembered approval of the current project (kind, id, approved, summary) and
    /// the store files that are not honoured. Needs no API key.
    List {
        /// Print one JSON object: `project`, `store`, `approvals`, `ignored`.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TraceCommand {
    /// Print a trace file as a table (turn, step, class, exit, command or path), with each
    /// turn's verdict.
    Show {
        /// A session id (`<data_dir>/traces/<id>.jsonl`) or the path of a trace file.
        session: String,
    },
    /// Recompute the verdict of each turn and print it: one summary line per turn, or one
    /// `Verdict` JSON object per line with `--json`. An event stream has no working-tree delta:
    /// its verdicts carry the `tree_unobserved` gap and shell writes are read from the command.
    Replay {
        /// Trace files or `events.jsonl` streams.
        #[arg(required = true, num_args = 1..)]
        files: Vec<std::path::PathBuf>,
        /// Print one JSON object per turn.
        #[arg(long)]
        json: bool,
        /// Project root of an event stream: absolute paths under it are made relative.
        #[arg(long)]
        root: Option<std::path::PathBuf>,
        /// A `verify.protected` glob (project-relative); repeat for several.
        #[arg(long)]
        protected: Vec<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum LearnMode {
    Tui,
    Run,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    /// The answer text on stdout, tool and error notes on stderr.
    Text,
    /// One `AgentEvent` JSON object per line.
    Json,
}

fn main() -> ExitCode {
    // T54B, SB0: `hae __session --iso=… <program> <args>…`, the launcher of the engine's children
    // (`hae_config::child`), before any runtime thread exists (a Linux namespace needs one thread).
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(hae_config::child::LAUNCH_ARG.as_ref()) {
        return launch::run();
    }
    // T144-001: an engine lives long and is started by a `hae serve` or the app, not through the
    // launcher: what it was handed by accident goes now, before the runtime opens anything.
    #[cfg(unix)]
    if std::env::args_os().nth(1).is_some_and(|a| a == "serve")
        && std::env::args_os().any(|a| a == "--app")
    {
        hae_config::child::close_inherited();
    }
    // T103-007: `hae … | head` closes the pipe while a command prints: `print!` panics then. The
    // panic still unwinds (a running turn is dropped as before), without a word.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !closed_pipe(info.payload()) {
            previous(info);
        }
    }));
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => {
            let run = std::panic::AssertUnwindSafe(|| {
                runtime.block_on(async {
                    #[cfg(unix)]
                    let code = until_signal(start()).await;
                    #[cfg(not(unix))]
                    let code = start().await;
                    code
                })
            });
            std::panic::catch_unwind(run).unwrap_or_else(|panic| match closed_pipe(&*panic) {
                // what a shell reports for a program its closed pipe stopped (128 + SIGPIPE)
                true => ExitCode::from(141),
                false => std::panic::resume_unwind(panic),
            })
        }
        Err(e) => {
            eprintln!("hae: cannot start the runtime: {e}");
            ExitCode::FAILURE
        }
    }
}

/// T114: no command outlives `hae`. A signal that would end it stops them first (they have sessions
/// of their own, so the terminal's signal does not reach them). `serve` ends on Ctrl+C by itself.
#[cfg(unix)]
async fn until_signal(work: impl Future<Output = ExitCode>) -> ExitCode {
    use tokio::signal::unix::{SignalKind, signal};
    let serve = matches!(
        Cli::try_parse().map(|c| c.command),
        Ok(Some(Command::Serve { stdio: false, .. }))
    );
    let stop = || async {
        let _ = tokio::task::spawn_blocking(hae_config::tree::stop_all).await;
    };
    let mut caught: Vec<_> = (ending_signals().into_iter())
        .filter(|n| !(serve && *n == SignalKind::interrupt().as_raw_value()))
        .filter_map(|n| Some((n, signal(SignalKind::from_raw(n)).ok()?)))
        .collect();
    let next = std::future::poll_fn(|cx| {
        (caught.iter_mut())
            .find_map(|(n, s)| matches!(s.poll_recv(cx), Poll::Ready(Some(()))).then_some(*n))
            .map_or(Poll::Pending, Poll::Ready)
    });
    let number = tokio::select! {
        code = work => {
            stop().await;
            return code;
        }
        number = next => number,
    };
    // `work` is dropped: the front end says nothing about what the stop does to the turn.
    stop().await;
    // Not a return: the runtime would wait for whatever blocks on the terminal or a pipe.
    std::process::exit(128 + number)
}

/// T117-005: every signal that would end `hae` by default and may be caught. Not those of a crash
/// (SEGV, ABRT and the like), nor SIGPIPE, which Rust ignores.
#[cfg(unix)]
fn ending_signals() -> Vec<i32> {
    use nix::sys::signal::Signal::*;
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut signals = vec![
        SIGTERM, SIGHUP, SIGINT, SIGQUIT, SIGUSR1, SIGUSR2, SIGALRM, SIGVTALRM, SIGPROF, SIGXCPU,
        SIGXFSZ,
    ];
    // Elsewhere SIGIO is ignored by default.
    #[cfg(target_os = "linux")]
    signals.extend([SIGIO, SIGPWR, SIGSTKFLT]);
    signals.into_iter().map(|s| s as i32).collect()
}

/// Whether a panic is `print!` or `eprint!` finding its pipe closed.
fn closed_pipe(panic: &(dyn std::any::Any + Send)) -> bool {
    panic
        .downcast_ref::<String>()
        .is_some_and(|m| m.starts_with("failed printing to std") && m.contains("Broken pipe"))
}

async fn start() -> ExitCode {
    // fix-T91r: every reader of a file sent on judges it by the credential table from the start.
    hae_core::install_door();
    // SB2 `[SA1]`: on Linux the launcher is the running program itself, whatever its path holds
    // now (a command cannot swap the file the engine starts outside every policy).
    let running = std::path::Path::new("/proc/self/exe");
    if cfg!(target_os = "linux") && running.exists() {
        hae_config::child::set_launcher(running.to_owned());
    } else if let Ok(exe) = std::env::current_exe() {
        hae_config::child::set_launcher(exe);
    }
    // TK6 (audit F13): git runs this binary as the team clone's `GIT_ASKPASS`.
    if let Ok(host) = std::env::var(hae_team::repo::ASKPASS_ENV) {
        return askpass(&host).await;
    }
    let cli = Cli::parse();
    // T54-011: a verb that acts for the person refuses when a session started it (the one table
    // `hae_core::PERSON_VERBS`, which also makes a `bash` command naming it a forced ask).
    if matches!(
        cli.command,
        Some(
            Command::Knowledge { .. }
                | Command::Team { .. }
                | Command::Forge { .. }
                | Command::Mcp { .. }
                | Command::Key { .. }
                | Command::Doctor
                | Command::Models { .. }
                | Command::Update { .. }
        )
    ) && let Some(verb) = hae_core::person_verb(&std::env::args().skip(1).collect::<Vec<_>>())
        && let Err(e) = knowledge_cmd::refuse_under_session(&verb)
    {
        return failed(e);
    }
    // T54-014: a front end that makes this process a person's (the terminal UI, the paired page,
    // the desktop app, the set-up) does not start for a session's child; `hae run`, `hae acp` and `serve --stdio`
    // do, and refuse the engine's person-only commands (`hae_core::commands::PERSON_COMMANDS`).
    let person_front = matches!(
        cli.command,
        None | Some(Command::Setup | Command::App | Command::Serve { stdio: false, .. })
    );
    if person_front && std::env::var_os(hae_config::UNDER_SESSION).is_some() {
        eprintln!(
            "hae: a Haecceity session started this command; the terminal UI, `hae serve`, \
             `hae app` and `hae setup` are for you: run them in your own terminal"
        );
        return ExitCode::from(2);
    }
    // The rename: said once, on stderr, before the TUI takes the screen.
    let env_notice = hae_config::legacy::env_notice(
        std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()),
    );
    for line in env_notice
        .into_iter()
        .chain(hae_config::legacy::migrate_user_dirs())
    {
        eprintln!("{line}");
    }
    init_logging();
    // TD1, FR3: with no subcommand on a terminal, a missing key opens the set-up (§5.5)
    let setup = matches!(cli.command, Some(Command::Setup));
    let interactive = {
        use std::io::IsTerminal;
        (cli.command.is_none() || setup)
            && std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal()
    };
    if setup && !interactive {
        eprintln!(
            "hae: hae setup needs a terminal; without one, save a key with: printf %s \"$KEY\" | hae key set <provider>"
        );
        return ExitCode::from(2);
    }
    let result = if setup {
        Ok(None)
    } else {
        run(cli).await.map(Some)
    };
    match result {
        Ok(Some(code)) => code,
        Ok(None) => setup_then_session(true).await,
        Err(e)
            if interactive
                && matches!(
                    e.downcast_ref::<hae_provider::ProviderError>(),
                    Some(hae_provider::ProviderError::MissingApiKey { .. })
                ) =>
        {
            setup_then_session(false).await
        }
        Err(e) => failed(e),
    }
}

/// `--no-project`: the working folder is the home, also of what this process starts without naming
/// one, and the project Haecceity's own empty folder (the second), checked before anything is loaded.
fn no_project() -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let data = hae_config::data_dir().ok_or("no data folder: HOME is not set")?;
    let folder = hae_config::places::make_no_project(&data)?;
    let home = std::env::home_dir().ok_or("no home folder: HOME is not set")?;
    let cwd = std::env::set_current_dir(&home)
        .and_then(|()| std::env::current_dir())
        .map_err(|e| format!("{}: {e}", home.display()))?;
    Ok((cwd, folder))
}

/// SB0 (SANDBOX-CHILDREN.md §4.5): never silent; where an engine is about to start, the
/// isolation's line when it is not full, on stderr before the TUI takes the screen (`hae serve`
/// says it after its banner, `hae_serve::run`).
fn say_isolation() {
    if let Some(line) = hae_config::child::isolation().and_then(hae_config::child::Mode::start_line)
    {
        eprintln!("{line}");
    }
}

/// FR3: the set-up, then (when the person started) the session in this process with the config
/// loaded again. `again`: `hae setup`, so leaving it is not a failure.
async fn setup_then_session(again: bool) -> ExitCode {
    let mut cli = Cli::parse();
    cli.command = None;
    match setup_cmd::run(cli.model.as_deref(), cli.agent.as_deref(), again).await {
        Ok(hae_tui::SetupEnd::Started(_)) => run(cli).await.unwrap_or_else(failed),
        Ok(hae_tui::SetupEnd::Left) => {
            eprintln!("hae setup opens this again.");
            if again {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => failed(e),
    }
}

fn failed(e: anyhow::Error) -> ExitCode {
    tracing::error!("{e:#}");
    eprintln!("hae: {e:#}");
    // First run with no key: what to do next (work item 15).
    if let Some(hae_provider::ProviderError::MissingApiKey { tried }) =
        e.downcast_ref::<hae_provider::ProviderError>()
    {
        eprintln!("{}", doctor_cmd::no_key_help(tried));
    }
    ExitCode::FAILURE
}

/// Answers git's credential prompt (`argv[1]`) for the team clone: the token of `host` from the
/// person's sign-in (`hae forge login`) or `forge.<host>.token_env`, read here again so it
/// never travels through an argument or the environment. Prints nothing for any other host or
/// prompt; never logs.
async fn askpass(host: &str) -> ExitCode {
    // T48-016: only the git process the engine started holds a live ticket; any other caller
    // (the model's bash, a hook, a server) gets nothing.
    let ticket = std::env::var(hae_team::repo::ASKPASS_TICKET_ENV).unwrap_or_default();
    if !askpass_tickets().is_some_and(|d| hae_team::repo::ticket_valid(&d, &ticket, host)) {
        return ExitCode::FAILURE;
    }
    let prompt = std::env::args().nth(1).unwrap_or_default();
    // No project layer: git runs this inside the team clone, whose files are the team's.
    let Ok((_, loaded)) = hae_host::load_config(std::path::PathBuf::from("/"), None, None, None)
    else {
        return ExitCode::FAILURE;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let data = hae_config::data_dir();
    let config = loaded.config.forge.get(host);
    let mut token = hae_forge::auth::git_token(host, config, data.as_deref(), now);
    // An expired sign-in (GitHub's expire after 8 hours, a Gitea's after one): refreshed
    // before git gets it, through the host's own adapter and rule (GT4, audit finding 10).
    if token.is_none()
        && let Some(dir) = data.as_deref()
    {
        let test = hae_forge::test_url();
        let gitea = config
            .and_then(|c| c.kind.as_deref())
            .is_some_and(|k| k.eq_ignore_ascii_case("gitea"));
        token = if gitea {
            match hae_forge::host::rule(host, config) {
                Ok(rule) => {
                    hae_forge::gitea::Gitea::new(host, test.as_ref().map(|t| format!("{t}/api/v1")))
                        .with_rule(rule)
                        .with_store(Some(dir), test, config.and_then(|c| c.client_id.clone()))
                        .current_token()
                        .await
                }
                Err(e) => Err(e),
            }
        } else {
            hae_forge::github::GitHub::new(host, test.clone())
                .with_store(Some(dir), test, hae_forge::github::client_id(host, config))
                .current_token()
                .await
        }
        .ok()
        .flatten();
    }
    match token.and_then(|t| hae_team::repo::askpass_answer(&prompt, host, &t)) {
        Some(answer) => {
            println!("{answer}");
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}

/// `<data_dir>/forge-auth/askpass`: the askpass tickets (T48-016).
fn askpass_tickets() -> Option<std::path::PathBuf> {
    hae_config::data_dir().map(|d| d.join(hae_forge::auth::AUTH_DIR).join("askpass"))
}

/// Makes this binary the team clone's `GIT_ASKPASS` for `remote` (audit F13, GT4); the one
/// rule lives in `hae_core::team_start::arm_askpass`, which the start page's verbs use too (TS1).
pub(crate) fn team_askpass(remote: &str, config: &hae_config::Config) {
    hae_core::team_start::arm_askpass(remote, config, hae_config::data_dir().as_deref());
}

async fn run(cli: Cli) -> Result<ExitCode> {
    if let Some(Command::PdfExtract) = cli.command {
        return Ok(ExitCode::from(hae_web::extract::pdf::child_main() as u8));
    }
    if cli.yolo && cli.command.is_some() {
        // `--yolo` is a TUI flag; clap only refuses it after the subcommand (`hae run --yolo`).
        usage_error("--yolo starts the TUI and takes no subcommand");
    }
    if let Some(Command::Learn { days, mode, json }) = cli.command {
        return learn(days, mode, json);
    }
    if let Some(Command::Skills { command }) = cli.command {
        return hae_skills::run(command, hae_config::data_dir().as_deref()).await;
    }
    if let Some(Command::Update { check }) = cli.command {
        // No config: a file that does not load must not keep the person from an update.
        return update_cmd::run(check).await;
    }
    if let Some(Command::Trace { command }) = cli.command {
        return match command {
            TraceCommand::Show { session } => trace_show(&session),
            TraceCommand::Replay {
                files,
                json,
                root,
                protected,
            } => trace_replay(&files, json, root.as_deref(), protected),
        };
    }
    if let Some(Command::Serve {
        app: true,
        yolo: true,
        behind: None,
        ..
    }) = cli.command
    {
        usage_error("the desktop app has no --yolo");
    }
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    if let Some(Command::App) = cli.command {
        // T134-007: the mode reaches the window's engines; dropped, a chat could start looser.
        let mode = cli.permission_mode.and_then(|m| m.to_possible_value());
        return Ok(app_cmd::run(&cwd, mode.as_ref().map(|m| m.get_name())));
    }
    // Before any child starts: the socket is nobody else's.
    let channel = match cli.command {
        Some(Command::Serve { app: true, .. }) => match hae_serve::app::Channel::take() {
            Ok(channel) => Some(channel),
            Err(_) => {
                eprintln!("hae: the desktop app starts `hae serve --app` itself: use `hae app`");
                return Ok(ExitCode::from(2));
            }
        },
        _ => None,
    };
    if let Some(Command::Serve {
        parent: Some(parent),
        ..
    }) = &cli.command
        && parent != env!("CARGO_PKG_VERSION")
    {
        // [S109]: before a config is read or a folder made. An update changed this file under a window
        // that runs.
        if let Some(channel) = channel {
            channel.of_another_version(env!("CARGO_PKG_VERSION"));
        }
        eprintln!("hae: Haecceity was updated: start it again");
        return Ok(ExitCode::from(2));
    }
    if let Some(Command::Doctor) = cli.command {
        // Before loading: an invalid config is one of the things it reports.
        return Ok(doctor_cmd::run(cwd, cli.model.as_deref()).await);
    }
    let check = match &cli.command {
        Some(Command::Run { check, .. }) => check.as_deref(),
        _ => None,
    };
    // SIDEBAR.md D10: the page of a `hae serve` started in the home, or above it, has no folder.
    let no_folder = match &cli.command {
        Some(Command::Serve {
            app: false,
            stdio: false,
            ..
        }) => hae_config::projects::judge(&cwd) == Err(hae_protocol::wire::PlacesRefusal::Home),
        Some(Command::Serve { no_project, .. }) => *no_project,
        _ => false,
    };
    let (cwd, project) = match cli.command {
        Some(Command::Serve { .. }) if no_folder => match no_project() {
            Ok(found) => found,
            Err(why) => {
                eprintln!("hae: {why}");
                return Ok(ExitCode::from(2));
            }
        },
        // It works in the empty folder, and only names the one that is not there.
        Some(Command::Serve { gone: Some(_), .. }) => match no_project() {
            Ok((_, folder)) => {
                std::env::set_current_dir(&folder).context("cannot enter the empty folder")?;
                (folder.clone(), folder)
            }
            Err(why) => {
                eprintln!("hae: {why}");
                return Ok(ExitCode::from(2));
            }
        },
        _ => (cwd.clone(), cwd),
    };
    let (options, loaded) =
        hae_host::load_config(project, cli.model.as_deref(), cli.agent.as_deref(), check)?;
    if matches!(&cli.command, Some(Command::Serve { gone, .. })
        if (no_folder || gone.is_some()) != loaded.no_project)
    {
        // Never with half its rules, nor by its folder alone.
        eprintln!("hae: this folder is Haecceity's own, for the chats with no folder");
        return Ok(ExitCode::from(2));
    }
    // SB0: the isolation of every child, decided before the first one starts; T90-003: with the
    // config files that hold a key among its rows.
    hae_core::note_secret_files(&loaded);
    hae_core::isolation::set_for_process(Some(&loaded.config.isolation));
    if let Some(remote) = loaded.config.team.repository.as_deref() {
        team_askpass(remote, &loaded.config);
    }
    if let Some(Command::Extensions) = cli.command {
        return extensions(&loaded);
    }
    if let Some(Command::Commands { json }) = cli.command {
        return commands(&loaded, json);
    }
    if let Some(Command::Trust {
        command: TrustCommand::List { json },
    }) = &cli.command
    {
        return trust_list(&loaded.project_root, *json);
    }
    if let Some(Command::Knowledge { command }) = cli.command {
        return knowledge_cmd::run(command, &loaded);
    }
    if let Some(Command::Team { command }) = cli.command {
        return team_cmd::run(command, &loaded);
    }
    if let Some(Command::Forge { command }) = cli.command {
        return forge_cmd::run(command, &loaded).await;
    }
    if let Some(Command::Mcp { command }) = cli.command {
        let config_dir = options.global_dir.clone().or_else(hae_config::config_dir);
        return mcp_cmd::run(command, &loaded, config_dir, hae_config::data_dir()).await;
    }
    if let Some(Command::Key { command }) = cli.command {
        return Ok(key_cmd::run(command, &loaded, &options));
    }
    if let Some(Command::Web { command }) = cli.command {
        let config_dir = options.global_dir.clone().or_else(hae_config::config_dir);
        return web_cmd::run(command, &loaded, config_dir).await;
    }
    if let Some(Command::Serve {
        port,
        open,
        stdio,
        app: _,
        no_project: _,
        gone,
        parent,
        sleeps,
        behind,
        mut yolo,
        max_sessions,
    }) = cli.command
    {
        if yolo
            && let Some(why) = yolo_refusal(
                euid(),
                options.env.get("IS_SANDBOX").map(String::as_str),
                loaded.project_root.join(".git").exists(),
            )
        {
            eprintln!("hae: {why}");
            if behind.is_none() {
                return Ok(ExitCode::from(2));
            }
            // One project of several, which the page opened: its chats go without.
            yolo = false;
        }
        // The same checks as the TUI (the main model's key) before anything is served; 0.3.1 FR4
        // (Q7): with no key the page serves and opens on the set-up. `--stdio` fails as before.
        let providers = hae_host::providers(&loaded, &options);
        let model = loaded
            .config
            .model
            .as_deref()
            .unwrap_or(hae_config::DEFAULT_MODEL);
        let main_provider = loaded.config.parse_model_ref(model).0;
        match providers.get(&main_provider) {
            // Its parent said it.
            Err(hae_provider::ProviderError::MissingApiKey { .. }) if behind.is_some() => {}
            Err(hae_provider::ProviderError::MissingApiKey { .. }) if !stdio => {
                eprintln!("No key for {main_provider}: the page opens on the set-up.");
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        // S2: each new chat loads the config again, so `/config set` applies to it.
        let mut host = hae_host::Host::setup(loaded, providers, cwd, hae_serve::web_commands())?
            .with_reload(options.clone());
        if let Some(folder) = gone {
            host = host.with_gone(folder);
        }
        let options = hae_serve::run::RunOptions {
            port,
            open,
            stdio,
            app: channel,
            parent: parent.map(|_| hae_serve::run::Parent { sleeps }),
            behind,
            first_args: [("--model", &cli.model), ("--agent", &cli.agent)]
                .into_iter()
                .filter_map(|(flag, value)| Some([flag.into(), value.clone()?.into()]))
                .flatten()
                .collect(),
            yolo_allowed: yolo,
            start_mode: cli.permission_mode.map(Into::into),
            max_sessions,
            version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        return Ok(ExitCode::from(hae_serve::run::run(host, options).await));
    }
    if let Some(Command::Acp) = cli.command {
        // The TUI's key check before the editor gets an answer; no front-end commands.
        let providers = hae_host::providers(&loaded, &options);
        // SK5: `/skills reload` loads the config files again.
        let host =
            hae_host::Host::new(loaded, providers, cwd, Vec::new())?.with_reload(options.clone());
        say_isolation();
        return Ok(ExitCode::from(hae_acp::run_stdio(host).await));
    }
    if cli.yolo
        && let Some(why) = yolo_refusal(
            euid(),
            options.env.get("IS_SANDBOX").map(String::as_str),
            loaded.project_root.join(".git").exists(),
        )
    {
        eprintln!("hae: {why}");
        return Ok(ExitCode::from(2));
    }
    let providers = hae_host::providers(&loaded, &options);

    let (format, auto, questions, prompt) = match cli.command {
        Some(Command::Models { provider }) => {
            // T99-009: the provider of the model in use, as every other command means it.
            let id = provider.unwrap_or_else(|| {
                let model = loaded.config.model.as_deref().unwrap_or(DEFAULT_MODEL);
                loaded.config.parse_model_ref(model).0
            });
            let id = id.as_str();
            let claude = match id == hae_config::CLAUDE_SUBSCRIPTION {
                true => hae_host::claude_listing(&loaded, &options.env).await,
                false => None,
            };
            let models = match claude {
                Some((models, why)) => {
                    if let Some(why) = why {
                        eprintln!("hae: {why}");
                    }
                    models
                }
                None => providers.get(id)?.list_models().await?,
            };
            for model in models {
                let reference = loaded.config.model_ref(id, &model);
                let note = hae_provider::profile::builtin(id, &model).and_then(|p| p.note);
                match note {
                    Some(note) => println!("{reference}  ({note})"),
                    None => println!("{reference}"),
                }
            }
            return Ok(ExitCode::SUCCESS);
        }
        Some(Command::Run {
            format,
            auto,
            questions,
            prompt,
            ..
        }) => {
            let prompt = prompt.join(" ");
            if prompt.trim().is_empty() {
                usage_error("the prompt is empty: hae run \"<what to do>\"");
            }
            (format, auto, questions, Some(prompt))
        }
        None => {
            use std::io::IsTerminal;
            if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
                eprintln!(
                    "hae: the terminal UI needs a terminal; without one use `hae run \"<what to \
                     do>\"` (`hae --help` lists the commands)"
                );
                return Ok(ExitCode::from(2));
            }
            (Format::Text, false, false, None)
        }
        Some(
            Command::Learn { .. }
            | Command::Trace { .. }
            | Command::Skills { .. }
            | Command::Doctor
            | Command::App
            | Command::Update { .. }
            | Command::PdfExtract,
        ) => {
            unreachable!("dispatched before loading the config")
        }
        Some(
            Command::Extensions
            | Command::Commands { .. }
            | Command::Trust { .. }
            | Command::Knowledge { .. }
            | Command::Team { .. }
            | Command::Forge { .. }
            | Command::Mcp { .. }
            | Command::Key { .. }
            | Command::Web { .. }
            | Command::Serve { .. }
            | Command::Acp
            | Command::Setup,
        ) => {
            unreachable!("dispatched before the API key")
        }
    };
    let mode = start_mode(
        cli.permission_mode,
        cli.yolo,
        &loaded.config,
        prompt.is_some(),
    );
    // Validate everything the engine would only report as an event, so errors reach stderr
    // before the TUI takes the screen.
    let model = loaded
        .config
        .model
        .clone()
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned());
    let host = hae_host::Host::new(loaded, providers, cwd, hae_tui::builtin_commands())?
        .with_reload(options.clone());
    let resume = host.resolve_resume(cli.continue_session, cli.session)?;
    // The resumed transcript, shown by the TUI before the first prompt (T29-002).
    let history = host.history(resume.as_deref())?;
    let loaded = host.loaded();
    let tui = loaded.config.tui.clone();
    let strict = loaded.config.verify.strict;
    tracing::info!(model = %model, headless = prompt.is_some(), "starting engine");

    let builtins = host.builtin_defs();
    let first = match prompt
        .map(|prompt| {
            // T42-009: the engine drops a project look-alike of a built-in; say so at once
            if let Some((name, _)) = cmd::parse_slash(&prompt)
                && loaded.project_commands.contains(name)
                && let Some(d) = cmd::shadowed(&builtins, name)
                && cmd::find(&builtins, name).is_none()
            {
                return Err(format!(
                    "project command {} looks like the built-in /{}; the project command is ignored",
                    visible(name),
                    d.name
                ));
            }
            first_op(prompt, loaded, &builtins)
        })
        .transpose()
    {
        Ok(first) => first,
        // An unknown `/name` or a TUI-only command never reaches the model as text.
        Err(message) => {
            eprintln!("hae: {message}");
            return Ok(ExitCode::from(2));
        }
    };
    // KRET: the TUI's once-a-day line about expired knowledge rows, read before the engine opens
    // the store.
    let purge_notice = first.is_none().then(|| {
        hae_core::knowledge::startup_purge_notice(
            &loaded.config.knowledge,
            &loaded.project_root,
            hae_config::data_dir().as_deref(),
        )
    });
    let purge_notice = purge_notice.flatten();
    say_isolation();
    let handle = host.spawn(hae_host::SpawnOptions {
        resume,
        mode,
        yolo: cli.yolo,
        headless: first.is_some(),
        person: first.is_none(),
        questions: first.is_none() || questions,
        snippet_ask: first.is_none(),
        uploads: Default::default(),
    });
    let plan = mode == PermissionMode::Plan;
    match first {
        Some(first) => headless(handle, first, format, auto, plan, questions, strict).await,
        None => {
            let EngineHandle { ops, events, task } = handle;
            let host = std::sync::Arc::new(host);
            let catalogs = host.catalogs();
            let mut state = hae_tui::AppState::new(tui);
            state.set_project(project_view(&host));
            // FR3: no session file yet on this machine: one example question
            if host.store().list().is_ok_and(|l| l.is_empty()) {
                state.set_example(first_example(host.project_root()));
            }
            // V0.3.1 §5.3: what the engine's start build is reading, in the status line.
            let reading = hae_core::knowledge::progress_for(host.project_root());
            state.set_reading(Box::new(move || reading.snapshot()));
            state.set_agents(catalogs.agents.clone());
            // SUBAGENTS SA6 (Q-C): the composer says what `@<subagent>` does before Enter
            state.set_subagents(
                hae_core::person_subagents(&host.loaded().config),
                host.cwd().to_path_buf(),
            );
            state.set_builtins(catalogs.core_builtins.clone());
            // AT6: read again once a snippet is saved or deleted
            let source = host.clone();
            state.set_command_source(Box::new(move || {
                source.commands().iter().map(Into::into).collect()
            }));
            // UIB1: starred models first, in the table's order otherwise.
            let source = host.clone();
            state.set_model_source(Box::new(move || {
                let mut models = source.models();
                let favorites = &source.loaded().config.ui.favorite_models;
                models.sort_by_key(|m| !favorites.iter().any(|f| m.answers_to(f)));
                models
            }));
            state.set_pinned_models(catalogs.pinned.clone());
            state.restore(&history);
            state.set_mode(mode);
            state.allow_yolo(cli.yolo);
            if let Some(notice) = &purge_notice {
                state.startup_notice(notice);
            }
            // ST3a (§6.5, Q6): a weakening since the last start, said once in the first frame.
            if let Some(dir) = host.state_dir() {
                let tui = hae_config::settings_log::Viewer::Tui;
                for line in hae_host::start_notice::say_once(dir, tui) {
                    state.startup_notice(&line);
                }
                // UPDATE.md §8, U5: what is known, then the question behind the first frame.
                let check = host.loaded().config.update.check;
                if let Some(updates) = hae_host::update::Updates::here(dir, check) {
                    for line in updates.start_lines() {
                        state.startup_notice(&line);
                    }
                    tokio::spawn(async move { updates.check_daily().await });
                }
            }
            let result = hae_tui::run_with_state(state, ops.clone(), events).await;
            shutdown(ops, task).await;
            result?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// FR3: the empty screen's example on the first session of this machine.
fn first_example(root: &std::path::Path) -> String {
    let name = root
        .file_name()
        .map_or_else(String::new, |n| visible(&n.to_string_lossy()));
    format!("For example: how is {name} put together, and where does it start?")
}

/// TD1 (TUI-DESIGN §4.2): what the TUI's empty screen and the terminal's title say of the
/// project: its folder's name, the git branch (read from `.git/HEAD`, no process), when its last
/// session was, and what the knowledge store holds.
fn project_view(host: &hae_host::Host) -> hae_tui::Project {
    let root = host.project_root();
    let loaded = host.loaded();
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut facts = Vec::new();
    if let Some(head) = read_head(&root.join(".git/HEAD"))
        && let Some(branch) = head.trim().strip_prefix("ref: refs/heads/")
    {
        facts.push(visible(branch));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Ok(Some(last)) = host.store().latest(root) {
        facts.push(format!("last session {}", days_ago(now, last.updated_at)));
    }
    let knows = hae_core::knowledge::startup_knows_line(
        &loaded.config.knowledge,
        &loaded.project_root,
        hae_config::data_dir().as_deref(),
    );
    hae_tui::Project { name, facts, knows }
}

/// T50-002: `.git/HEAD` only when it is a regular file (a FIFO would block the read for good, a link
/// to a device never ends), and at most 256 bytes of it; anything else is "no branch".
fn read_head(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(256)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// `today`, `yesterday`, `N days ago` from two times in seconds (UTC days).
fn days_ago(now: u64, then: u64) -> String {
    match now / 86_400 - (then / 86_400).min(now / 86_400) {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        n => format!("{n} days ago"),
    }
}

/// The start permission mode (v0.2.1 §B4): `--yolo` > `--permission-mode` > `tui.permission_mode`
/// (TUI only; a project layer cannot set it) > `manual` in the TUI, `auto` headless. `--agent plan`
/// or the user's `default_agent: plan` is plan mode (core starts agent `build` in it).
fn start_mode(
    flag: Option<ModeArg>,
    yolo: bool,
    config: &hae_config::Config,
    headless: bool,
) -> PermissionMode {
    if config.default_agent.as_deref() == Some("plan") {
        return PermissionMode::Plan;
    }
    match (yolo, flag) {
        (true, _) => PermissionMode::Yolo,
        (false, Some(mode)) => mode.into(),
        (false, None) if headless => PermissionMode::Auto,
        (false, None) => config.tui.permission_mode.unwrap_or(PermissionMode::Manual),
    }
}

/// Why `hae --yolo` must not start: as root (`euid` 0) unless `IS_SANDBOX=1` (a container), or
/// outside a git repository.
fn yolo_refusal(euid: Option<u32>, is_sandbox: Option<&str>, git: bool) -> Option<&'static str> {
    if euid == Some(0) && is_sandbox != Some("1") {
        Some("--yolo as root needs IS_SANDBOX=1 (a container)")
    } else if !git {
        Some("--yolo needs a git repository, so its changes can be reviewed and undone")
    } else {
        None
    }
}

/// The effective user id; `None` where there is no such thing (Windows: no root check).
fn euid() -> Option<u32> {
    #[cfg(unix)]
    return Some(nix::unistd::geteuid().as_raw());
    #[cfg(not(unix))]
    None
}

/// A command-line error in clap's format, exit code 2.
fn usage_error(message: &str) -> ! {
    use clap::CommandFactory;
    Cli::command()
        .error(clap::error::ErrorKind::ArgumentConflict, message)
        .exit()
}

/// `hae extensions`: one row per agent, command, skill, hook, plugin and LSP server with its source
/// and status, `learned.md` with its size, then the warnings (the ones the engine would emit at startup).
/// `hae trust list`: the store of this project, read once, never written.
fn trust_list(project_root: &std::path::Path, json: bool) -> Result<ExitCode> {
    let state = hae_config::state_dir();
    let store = hae_core::TrustStore::open(state.as_deref(), project_root);
    // T54B: the approvals of your `mcp.json` servers, which hold in every project.
    let user = hae_core::TrustStore::user(state.as_deref());
    if json {
        let value = serde_json::json!({
            "project": store.project(),
            "store": store.dir(),
            "approvals": store.approvals().map(|a| a.shown()).collect::<Vec<_>>(),
            "ignored": store.problems,
            "user": {
                "store": user.dir(),
                "approvals": user.approvals().map(|a| a.shown()).collect::<Vec<_>>(),
                "ignored": user.problems,
            },
        });
        println!("{value}");
        return Ok(ExitCode::SUCCESS);
    }
    let mut rows = vec![["KIND", "ID", "APPROVED", "SUMMARY"].map(str::to_owned)];
    for approval in store.approvals() {
        rows.push([
            approval.kind.as_str().to_owned(),
            visible(&approval.id),
            civil_date(approval.approved_at),
            visible(&approval.shown().summary),
        ]);
    }
    match store.dir() {
        Some(dir) if rows.len() > 1 => {
            println!("{}", visible(&dir.display().to_string()));
            print_table(&rows);
        }
        Some(_) => println!("no remembered approvals for {}", visible(store.project())),
        None => println!("no trust store: no state directory or project root"),
    }
    let mut mine = vec![["KIND", "ID", "APPROVED", "SUMMARY"].map(str::to_owned)];
    for approval in user.approvals() {
        mine.push([
            approval.kind.as_str().to_owned(),
            visible(&approval.id),
            civil_date(approval.approved_at),
            visible(&approval.shown().summary),
        ]);
    }
    if let (Some(dir), true) = (user.dir(), mine.len() > 1) {
        println!(
            "{} (your mcp.json, every project)",
            visible(&dir.display().to_string())
        );
        print_table(&mine);
    }
    for problem in store.problems.iter().chain(&user.problems) {
        eprintln!("[trust] {}", visible(problem));
    }
    Ok(ExitCode::SUCCESS)
}

/// `secs` since the Unix epoch as a UTC `YYYY-MM-DD` (Hinnant's civil-from-days).
fn civil_date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Four left-aligned columns, two blanks apart.
fn print_table(rows: &[[String; 4]]) {
    let width = |column: usize| rows.iter().map(|r| r[column].len()).max().unwrap_or(0) + 2;
    let widths = [width(0), width(1), width(2)];
    for [a, b, c, d] in rows {
        println!(
            "{a:<w0$}{b:<w1$}{c:<w2$}{d}",
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2]
        );
    }
}

fn extensions(loaded: &hae_config::LoadedConfig) -> Result<ExitCode> {
    let (_, agent_warnings) = hae_core::resolve_agents(&loaded.config)?;
    let mut rows = vec![["KIND", "NAME", "SOURCE", "STATUS"].map(str::to_owned)];
    for agent in hae_core::builtin_agents() {
        rows.push(["agent".into(), agent.name, "built-in".into(), "ok".into()]);
    }
    let lsp = hae_core::lsp_statuses(&loaded.config, &loaded.project_root);
    let mut sources: Vec<_> = loaded.sources.iter().collect();
    // Agents, commands, skills, hooks, plugins, then LSP servers; each kind in layer order.
    sources.sort_by_key(|s| {
        ["agent", "command", "skill", "hook", "plugin", "lsp"]
            .iter()
            .position(|k| *k == s.kind)
    });
    for source in sources {
        let path = match &source.path {
            Some(path) => hae_config::display_path(path, &loaded.project_root),
            None => format!("{:?}", source.origin),
        };
        let mut status = source.status.clone();
        // The definition in effect also shows whether the server can run.
        if source.kind == "lsp"
            && !status.starts_with("shadowed")
            && let Some((_, available)) = lsp.iter().find(|(id, _)| *id == source.name)
        {
            // A server that cannot start replaces the `ok` of its definition.
            status = if available.starts_with("failed") {
                available.clone()
            } else {
                format!("{status}, {available}")
            };
        }
        // A skill the model would not be offered says what it needs (SK2; MCP tools unknown here).
        if source.kind == "skill"
            && status == "ok"
            && let Some(skill) = loaded
                .skills
                .iter()
                .find(|s| Some(&s.file) == source.path.as_ref())
            && let Err(needs) = hae_config::readiness(skill, hae_config::BUILTIN_TOOLS)
        {
            status = needs;
        }
        if let Some(plugin) = &source.plugin {
            status = format!("{status} (plugin {plugin})");
        }
        rows.push([source.kind.into(), source.name.clone(), path, status]);
    }
    for (id, available) in &lsp {
        if !loaded
            .sources
            .iter()
            .any(|s| s.kind == "lsp" && s.name == *id)
        {
            rows.push([
                "lsp".into(),
                id.clone(),
                "built-in".into(),
                available.clone(),
            ]);
        }
    }
    let learned = hae_core::read_learned(&loaded.project_root);
    if let Some((path, _, _)) = &learned {
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        rows.push([
            "learned".into(),
            "learned.md".into(),
            hae_core::LEARNED_FILE.into(),
            match loaded.config.extensions.project {
                true => format!("{size} bytes"),
                false => "off (extensions.project is false)".into(),
            },
        ]);
    }
    print_table(&rows);
    let learned_warning = learned
        .filter(|_| loaded.config.extensions.project)
        .and_then(|(_, _, warning)| warning);
    for warning in loaded
        .warnings
        .iter()
        .chain(&agent_warnings)
        .chain(&learned_warning)
    {
        println!("warning: {warning}");
    }
    Ok(ExitCode::SUCCESS)
}

/// `hae learn`: the rotated file, then the current one, summarised.
fn learn(days: u64, mode: LearnMode, json: bool) -> Result<ExitCode> {
    let path = hae_host::ledger_path().context("cannot determine the state directory")?;
    let mut lines = String::new();
    for file in [hae_core::rotated(&path), path] {
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                lines.push_str(&text);
                lines.push('\n');
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", file.display())),
        }
    }
    let mode = match mode {
        LearnMode::Tui => Some("tui"),
        LearnMode::Run => Some("run"),
        LearnMode::All => None,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let report = hae_core::summarize(&lines, days, mode, now);
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        print!("{}", report.to_text());
    }
    Ok(ExitCode::SUCCESS)
}

/// `hae trace show`: the trace file of a session id, or the file at that path.
fn trace_show(session: &str) -> Result<ExitCode> {
    let path = match std::path::Path::new(session) {
        p if p.is_file() => p.to_path_buf(),
        _ => hae_config::data_dir()
            .context("cannot determine the data directory")?
            .join("traces")
            .join(format!("{session}.jsonl")),
    };
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    print!("{}", trace_table(&text));
    Ok(ExitCode::SUCCESS)
}

/// The rows of `hae trace show`: one per `call` record (a subagent's marked `[sub]`), one per
/// `subagent` record, each top-level verdict's summary and each `note` (RETR's lookup
/// outcome). Other records and unreadable lines are skipped.
fn trace_table(text: &str) -> String {
    use hae_core::{ExitStatus, TraceRecord};
    let mut out = format!(
        "{:<4} {:<4} {:<6} {:<10} {}\n",
        "turn", "step", "class", "exit", "command or path"
    );
    let records: Vec<TraceRecord> = (text.lines())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let left = hae_core::left(&records);
    for (record, left) in records.into_iter().zip(left) {
        match record {
            TraceRecord::Turn {
                turn, child: None, ..
            } if left => out.push_str(&format!("{turn:<4} left the chat\n")),
            TraceRecord::Call {
                turn,
                step,
                tool,
                class,
                paths,
                command,
                exit,
                child,
                ..
            } => {
                let class = serde_json::to_value(class).unwrap_or_default();
                let exit = match exit {
                    ExitStatus::Code(n) => n.to_string(),
                    ExitStatus::Signal(n) => format!("signal {n}"),
                    ExitStatus::NotApplicable => "-".into(),
                    other => serde_json::to_value(other)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                };
                let what = match command {
                    Some(c) => {
                        c.lines().next().unwrap_or("").to_owned()
                            + if c.contains('\n') { " …" } else { "" }
                    }
                    None => [tool.as_str()]
                        .into_iter()
                        .chain(paths.first().map(String::as_str))
                        .collect::<Vec<_>>()
                        .join(" "),
                };
                let sub = if child.is_some() { "[sub] " } else { "" };
                out.push_str(&format!(
                    "{turn:<4} {step:<4} {:<6} {exit:<10} {sub}{what}\n",
                    class.as_str().unwrap_or("")
                ));
            }
            TraceRecord::Verdict {
                turn,
                verdict,
                child: None,
                ..
            } => out.push_str(&format!("{turn:<4} verdict  {}\n", verdict.summary)),
            // SUBAGENTS §9.3: one row per child, `[sub explore ro 7 steps 41 s]`.
            TraceRecord::Subagent {
                turn,
                step,
                end,
                agent,
                read_only,
                steps,
                seconds,
                ..
            } => out.push_str(&format!(
                "{turn:<4} {step:<4} {:<6} {:<10} [sub {}{} {steps} steps {seconds} s]\n",
                "task",
                visible(&end),
                visible(agent.as_deref().unwrap_or("subagent")),
                if read_only { " ro" } else { "" },
            )),
            // RETR's per-turn lookup outcome and the cap notice: harness-written text only.
            TraceRecord::Note { turn, text } => out.push_str(&format!(
                "{turn:<4} note     {}\n",
                hae_protocol::text::visible(&text)
            )),
            _ => {}
        }
    }
    out
}

/// `hae trace replay`: each file is a trace file when its first line is a trace header, else an
/// event stream; the verdict of every turn is recomputed with `hae_core::judge` (no file
/// system: `verify.deliverables` is not checked).
fn trace_replay(
    files: &[std::path::PathBuf],
    json: bool,
    root: Option<&std::path::Path>,
    protected: Vec<String>,
) -> Result<ExitCode> {
    use hae_core::{Trace, TraceHeader, TraceRecord};
    use hae_protocol::Gap;
    let cfg = hae_config::VerifyConfig {
        protected,
        ..Default::default()
    };
    for file in files {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let mut lines = text.lines();
        let is_trace =
            (lines.next()).is_some_and(|l| serde_json::from_str::<TraceHeader>(l).is_ok());
        let (turns, skipped) = if is_trace {
            let records: Vec<Result<TraceRecord, _>> = lines.map(serde_json::from_str).collect();
            let skipped = records.iter().filter(|r| r.is_err()).count();
            (
                Trace::turns(records.into_iter().flatten().collect()),
                skipped,
            )
        } else {
            let events: Vec<Result<AgentEvent, _>> = (text.lines())
                .filter(|l| !l.trim().is_empty())
                .map(serde_json::from_str)
                .collect();
            let skipped = events.iter().filter(|e| e.is_err()).count();
            let events: Vec<AgentEvent> = events.into_iter().flatten().collect();
            (Trace::from_events(&events, root), skipped)
        };
        if skipped > 0 {
            eprintln!(
                "hae: {}: {skipped} unreadable lines skipped",
                file.display()
            );
        }
        let mut capped = false;
        for (n, records) in turns.iter().enumerate() {
            capped |= records.iter().any(
                |r| matches!(r, TraceRecord::Note { text, .. } if text.starts_with("trace capped")),
            );
            let mut verdict = hae_core::judge(records, &cfg, None);
            if !is_trace {
                verdict.gaps.push(Gap::TreeUnobserved);
            } else if capped {
                verdict.gaps.push(Gap::TraceCapped);
            }
            verdict.gaps.sort_by_key(|g| *g as u8);
            verdict.summary = hae_core::summary(&verdict);
            if json {
                println!("{}", serde_json::to_string(&verdict)?);
            } else {
                println!("{} turn {}: {}", file.display(), n + 1, verdict.summary);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The op of `hae run PROMPT`: a built-in command as the TUI runs it, a configured custom
/// command, or the prompt as is (also a `/path`, which is not a command name). `Err` (exit 2) for
/// an unknown `/name`, a TUI-only command or `/learn` without its agent.
fn first_op(
    prompt: String,
    loaded: &hae_config::LoadedConfig,
    builtins: &[CommandDef],
) -> Result<Op, String> {
    let config = &loaded.config;
    let Some((name, args)) = cmd::parse_slash(&prompt) else {
        return Ok(Op::UserInput {
            text: prompt,
            attachments: Vec::new(),
        });
    };
    let custom = |name: &str| Op::RunCommand {
        name: name.to_owned(),
        arguments: args.to_owned(),
        attachments: Vec::new(),
    };
    let def = match cmd::find(builtins, name) {
        // a user file replacing a `Prompt` built-in (a project one never reaches the config)
        Some(d) if d.class == Class::Prompt && config.command.contains_key(name) => {
            return Ok(custom(name));
        }
        Some(d) => d,
        None if config.command.contains_key(name) => return Ok(custom(name)),
        // a skill (SK4): the engine decides whether it may be used (ready, approved, allowed)
        None if loaded
            .skills
            .iter()
            .chain(loaded.installed_skills.iter().map(|i| &i.skill))
            .any(|s| cmd::normalize(&s.name) == cmd::normalize(name)) =>
        {
            return Ok(custom(name));
        }
        None => {
            let names = (builtins.iter().filter(|d| !d.hidden).map(|d| d.name))
                .chain(config.command.keys().map(String::as_str));
            return Err(cmd::unknown_message(name, &cmd::suggest(names, name)));
        }
    };
    match def.run {
        _ if !def.surfaces.headless => Err(format!("/{} needs the TUI", def.name)),
        Run::Engine => Ok(Op::Command {
            name: def.name.to_owned(),
            args: args.to_owned(),
        }),
        Run::Turn
            if def.name == "learn" && config.agent.get("learn").is_some_and(|a| a.disable) =>
        {
            Err("/learn: the learn agent is disabled".to_owned())
        }
        Run::Turn => Ok(custom(def.name)),
        Run::Frontend => Err(format!("/{} needs the TUI", def.name)),
    }
}

/// Every built-in command: core's, then the TUI's.
fn builtin_defs() -> Vec<CommandDef> {
    let mut defs = hae_core::commands::builtin_commands();
    defs.extend(hae_tui::builtin_commands());
    defs
}

/// `hae commands [--json]`: the built-ins, then the custom commands of the config.
fn commands(loaded: &hae_config::LoadedConfig, json: bool) -> Result<ExitCode> {
    let builtins = builtin_defs();
    let custom: Vec<(&String, String, bool)> = loaded
        .config
        .command
        .iter()
        .filter(|(name, _)| cmd::find(&builtins, name).is_none_or(|d| d.class == Class::Prompt))
        .map(|(name, c)| {
            let summary = c
                .description
                .clone()
                .unwrap_or_else(|| "custom command".into());
            (name, summary, loaded.project_commands.contains(name))
        })
        .collect();
    if json {
        let mut rows: Vec<serde_json::Value> = builtins
            .iter()
            .map(|d| {
                let mut row = serde_json::to_value(d).unwrap_or_default();
                row["source"] = "built-in".into();
                row
            })
            .collect();
        rows.extend(custom.iter().map(|(name, summary, project)| {
            serde_json::json!({
                "name": name,
                "summary": summary,
                "run": "turn",
                "source": if *project { "project" } else { "user" },
            })
        }));
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(ExitCode::SUCCESS);
    }
    let mut rows = vec![["NAME", "SOURCE", "RUNS IN", "SUMMARY"].map(str::to_owned)];
    for d in builtins.iter().filter(|d| !d.hidden) {
        let mut name = format!("/{}", d.name);
        for alias in d.aliases {
            name.push_str(&format!(", /{alias}"));
        }
        let surfaces = match (d.surfaces.headless, d.run) {
            (false, _) | (_, Run::Frontend) => "tui",
            _ => "tui, run",
        };
        rows.push([name, "built-in".into(), surfaces.into(), d.summary.into()]);
    }
    for (name, summary, project) in custom {
        let source = if project { "project" } else { "user" };
        rows.push([
            format!("/{name}"),
            source.into(),
            "tui, run".into(),
            visible(&summary),
        ]);
    }
    let width = |column: usize| rows.iter().map(|r| r[column].len()).max().unwrap_or(0) + 2;
    let widths = [width(0), width(1), width(2)];
    for [name, source, surfaces, summary] in &rows {
        println!(
            "{name:<w0$}{source:<w1$}{surfaces:<w2$}{summary}",
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2]
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// One turn: send the first op, print events until `TurnFinished`, answer permission asks.
/// Exit code 1 when the turn failed (including no answer after the reminders) or the engine stopped
/// without finishing it, [`DOOM_EXIT`]
/// when the doom stop (or too many refusals in a row) ended it, [`CHECK_EXIT`] when the declared check failed or `strict` rejects
/// the verdict.
async fn headless(
    handle: EngineHandle,
    first: Op,
    format: Format,
    auto: bool,
    plan: bool,
    questions: bool,
    strict: bool,
) -> Result<ExitCode> {
    let EngineHandle {
        ops,
        mut events,
        task,
    } = handle;
    // An engine that failed to start has already queued its error and dropped its ops receiver: the
    // send fails, and the events below still carry the reason (a fast machine reaches here after it).
    let _ = ops.send(first).await;
    // T60-007 (`[SA15]`): a consumer of the JSON stream is told of an isolation that is not fully
    // on, as the engine says its own warnings (`config: `), not only on stderr.
    if format == Format::Json
        && let Some(line) =
            hae_config::child::isolation().and_then(hae_config::child::Mode::start_line)
    {
        let notice = AgentEvent::Error {
            message: format!("config: {line}"),
        };
        println!("{}", serde_json::to_string(&notice)?);
    }
    let mut code = ExitCode::FAILURE;
    // UI5: the answers to asks, shared with a server slot opened with `auto_respond`.
    let mut responder = hae_core::Responder::new(auto, plan, questions);
    // Printed after the answer's closing newline, not in the middle of its line.
    let mut verdict_line = None;
    let mut check_failed = false;
    // SUBAGENTS SA2 (§8.6): the label of each running `task` call, for its child's lines.
    let mut labels = std::collections::HashMap::new();
    // The answer's last line is still open: the plan or question after it starts on its own (T108-003).
    let mut mid_line = false;
    // A tool call or a reminder came after the last text: what follows is another step (T119-009).
    let mut stepped = false;
    let mut last_error = None;
    while let Some(event) = events.recv().await {
        match &event {
            AgentEvent::ToolCallStarted { .. } | AgentEvent::Reminder { .. } => stepped = true,
            AgentEvent::TextDelta { text } if !text.is_empty() => {
                if std::mem::take(&mut stepped) && mid_line && format == Format::Text {
                    println!();
                }
                mid_line = !text.ends_with('\n');
            }
            AgentEvent::PermissionRequested { request }
                if format == Format::Text
                    && std::mem::take(&mut mid_line)
                    && [keys::EXIT_PLAN, keys::ASK_USER].contains(&request.permission.as_str()) =>
            {
                println!("\n");
            }
            _ => {}
        }
        match format {
            Format::Json => println!("{}", serde_json::to_string(&event)?),
            // The plan or the question is the run's result: its end is not told as an error.
            Format::Text if responder.delivered() && ends_with_result(&event) => {}
            // A refused command (`/review` with nothing to review) is said once (T108-005).
            Format::Text if matches!(&event, AgentEvent::TurnFinished { reason: TurnEnd::Failed { message } } if last_error.as_ref() == Some(message)) =>
            {
                println!();
            }
            Format::Text => {
                child_lines(&event, &mut labels);
                print_text(&event, auto, plan)
            }
        }
        if let Some(reply) = responder.on_event(&event) {
            if let Some(notice) = responder.take_notice() {
                eprintln!("{notice}");
            }
            let _ = ops.send(reply).await;
        }
        if let AgentEvent::Error { message } = &event {
            last_error = Some(message.clone());
        }
        match event {
            AgentEvent::TurnVerdict { verdict } => {
                // Hooks are checks for the verdict, not for the exit code (§B4).
                let check = verdict
                    .check
                    .as_ref()
                    .is_some_and(|c| c.source == "verify.command" && c.exit != ExitStatus::Code(0));
                let weak = matches!(
                    verdict.evidence,
                    Evidence::Failing | Evidence::Unchecked | Evidence::NoChange
                );
                check_failed = check || (strict && weak);
                if format == Format::Text {
                    verdict_line = Some(format!("[verdict] {}", visible(&verdict.summary)));
                }
            }
            // The whole answer to `Op::Command` (protocol 5): no turn follows.
            AgentEvent::CommandReply { is_error, .. } => {
                if !is_error {
                    code = ExitCode::SUCCESS;
                }
                break;
            }
            AgentEvent::TurnFinished { reason } => {
                if let Some(line) = verdict_line.take() {
                    eprintln!("{line}");
                }
                if responder.doom_stopped() {
                    code = ExitCode::from(DOOM_EXIT);
                } else if check_failed {
                    code = ExitCode::from(CHECK_EXIT);
                } else if match reason {
                    TurnEnd::Failed { .. } => false,
                    TurnEnd::PermissionRejected => responder.delivered(),
                    _ => true,
                } {
                    code = ExitCode::SUCCESS;
                }
                break;
            }
            _ => {}
        }
    }
    // Nothing reads them now, and a full channel would hold the engine's end (T99-001).
    drop(events);
    shutdown(ops, task).await;
    Ok(code)
}

/// The end of a plan run that gave its plan or question: the refused call and the turn's end.
fn ends_with_result(event: &AgentEvent) -> bool {
    match event {
        AgentEvent::ToolCallFinished {
            title, is_error, ..
        } => *is_error && [keys::EXIT_PLAN, keys::ASK_USER].contains(&title.as_str()),
        AgentEvent::TurnFinished { reason } => *reason == TurnEnd::PermissionRejected,
        _ => false,
    }
}

/// A multi-line stderr note (tool output, error messages): each line made `visible`, the line
/// breaks kept so compiler output and the like stay readable.
fn note(text: &str) -> String {
    text.lines().map(visible).collect::<Vec<_>>().join("\n")
}

/// A command reply for the terminal: lines and their padding kept, every character [`visible`]
/// would escape (controls, bidi and invisible marks) escaped one by one (T43-008).
fn reply_text(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            line.chars()
                .map(|c| {
                    let one = c.to_string();
                    if c == ' ' { one } else { visible(&one) }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `--format text`: answer text, the plan and a plan run's question go to stdout as written (the
/// run's output), command replies through [`reply_text`]; every stderr note shows model- or project-supplied text through `visible` (one line, controls
/// and bidi marks escaped; T40-009) or [`note`].
/// SUBAGENTS SA2 (§8.6): `[explore] started: <label>` when a child starts and
/// `[explore] finished: completed, 7 steps, 41 s` when its `task` call returns, on stderr. The
/// label is the call's `description`, else the first 40 characters of its `prompt` (model text,
/// escaped); the finished line reads the call's record, which the harness wrote.
fn child_lines(event: &AgentEvent, labels: &mut std::collections::HashMap<String, String>) {
    match event {
        AgentEvent::ToolCallStarted { call } if keys::is_task(&call.name) => {
            let args: serde_json::Value = serde_json::from_str(&call.arguments).unwrap_or_default();
            let label = match args["description"].as_str() {
                Some(d) if !d.trim().is_empty() => d.to_owned(),
                _ => args["prompt"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(40)
                    .collect(),
            };
            labels.insert(call.id.clone(), label);
        }
        AgentEvent::Subagent {
            parent_call_id,
            agent,
            event,
            ..
        } if matches!(event.as_ref(), AgentEvent::TurnStarted) => eprintln!(
            "[{}] started: {}",
            visible(agent),
            visible(labels.get(parent_call_id).map_or("", String::as_str))
        ),
        AgentEvent::ToolCallFinished {
            call_id, metadata, ..
        } => {
            if labels.remove(call_id).is_none() {
                return;
            }
            for child in metadata["children"].as_array().into_iter().flatten() {
                let text = |key: &str| visible(child[key].as_str().unwrap_or(""));
                eprintln!(
                    "[{}] finished: {}, {} steps, {} s",
                    text("agent"),
                    text("status"),
                    child["steps"].as_u64().unwrap_or(0),
                    child["seconds"].as_u64().unwrap_or(0)
                );
            }
        }
        _ => {}
    }
}

fn print_text(event: &AgentEvent, auto: bool, plan: bool) {
    match event {
        // hae's listing of project, server and model items: escaped (T43-008)
        AgentEvent::CommandReply {
            text,
            is_error: false,
            ..
        } => println!("{}", reply_text(text)),
        AgentEvent::CommandReply { text, .. } => eprintln!("hae: {}", reply_text(text)),
        AgentEvent::TextDelta { text } => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        AgentEvent::ToolCallStarted { call } => eprintln!("[tool] {}", visible(&call.name)),
        AgentEvent::ToolCallFinished {
            title,
            output,
            is_error: true,
            ..
        } => eprintln!("[tool error] {}: {}", visible(title), note(output)),
        AgentEvent::TrustPending {
            item,
            request,
            changed,
            content_not_bound,
            ..
        } => {
            // Nothing here approves it (TR2 §7): it stays pending and does not run.
            // T99-010: an item already in the person's own files needs a rule there, not a move.
            let how = match request.metadata["scope"] == "user" {
                true => {
                    "approve it in the TUI: /trust, or with a permission rule in your own config"
                }
                false => "approve it in the TUI: /trust, or allow it in a non-project config",
            };
            eprintln!(
                "[trust] pending {} {} ({how})",
                item.kind().as_str(),
                visible(&item.id)
            );
            // What it would run, as the TUI's dialog shows it (T30-001).
            for line in hae_tui::trust_lines(request).into_iter().flatten() {
                eprintln!("  {line}");
            }
            eprintln!(
                "  {}: {}",
                visible(&request.permission),
                visible(&request.patterns.join(" "))
            );
            if !changed.is_empty() {
                eprintln!(
                    "  changed since you approved it: {}",
                    visible(&changed.join(", "))
                );
            }
            if *content_not_bound {
                eprintln!("  content not bound: updates are not checked");
            }
        }
        AgentEvent::PermissionRequested { request }
            if hae_core::responder::is_trust(&request.permission) =>
        {
            eprintln!(
                "[permission] rejected {} {} (project code; approve it in the TUI or allow it in \
                 a non-project config)",
                visible(&request.permission),
                visible(&request.patterns.join(" "))
            );
            // What was asked, as the TUI's dialog shows it (T30-001).
            for line in hae_tui::trust_lines(request).into_iter().flatten() {
                eprintln!("  {line}");
            }
        }
        AgentEvent::PermissionRequested { request } if request.permission == keys::EXIT_PLAN => {
            println!("{}", request.metadata["plan"].as_str().unwrap_or_default());
        }
        AgentEvent::PermissionRequested { request } if request.permission == keys::ASK_USER => {
            // In plan mode the question is the run's output (stdout, as written); with
            // `--questions` the turn goes on, so it is a note (stderr, escapes made visible: T40-009).
            let shown = |text: &str| if plan { text.to_owned() } else { visible(text) };
            let question = request.metadata["question"].as_str().unwrap_or_default();
            let options = request.metadata["options"].as_array().into_iter().flatten();
            let lines = std::iter::once(format!("[question] {}", shown(question)))
                .chain(options.map(|o| format!("  - {}", shown(o.as_str().unwrap_or_default()))));
            for line in lines {
                if plan {
                    println!("{line}");
                } else {
                    eprintln!("{line}");
                }
            }
        }
        AgentEvent::PermissionRequested { request } if plan => {
            let outside = request.permission == keys::EXTERNAL_DIRECTORY;
            if !(outside && auto) {
                eprintln!(
                    "[permission] {}rejected {} {} ({})",
                    asker(request),
                    visible(&request.permission),
                    visible(&request.patterns.join(" ")),
                    if outside {
                        "use --auto to allow reading there"
                    } else {
                        "headless plan run"
                    }
                )
            }
        }
        AgentEvent::PermissionRequested { request }
            if hae_core::responder::unattended(&request.permission, &request.patterns)
                != hae_core::responder::Unattended::Once =>
        {
            // T47-001: a forced ask; `--auto` refuses it too.
            eprintln!(
                "[permission] {}rejected {} {} (--auto never approves this; answer it in the TUI)",
                asker(request),
                visible(&request.permission),
                visible(&request.patterns.join(" "))
            )
        }
        AgentEvent::PermissionRequested { request } if !auto => eprintln!(
            "[permission] {}rejected {} {} (use --auto to allow)",
            asker(request),
            visible(&request.permission),
            visible(&request.patterns.join(" "))
        ),
        AgentEvent::Retrying { message, .. } => eprintln!("[retry] {}", note(message)),
        // T51-007: the engine sends config warnings and the web notice as `config:` errors.
        AgentEvent::Error { message } if message.starts_with("config: ") => {
            eprintln!("[warning] {}", note(&message["config: ".len()..]))
        }
        AgentEvent::Error { message } => eprintln!("[error] {}", note(message)),
        AgentEvent::Subagent { agent, event, .. } => {
            if let AgentEvent::Error { message } = event.as_ref() {
                eprintln!("[{}] error: {}", visible(agent), note(message));
            }
        }
        AgentEvent::TurnFinished { reason } => {
            println!();
            match reason {
                TurnEnd::Completed => {}
                TurnEnd::Failed { message } => eprintln!("[failed] {}", note(message)),
                other => eprintln!("[turn ended] {other:?}"),
            }
        }
        _ => {}
    }
}

/// SUBAGENTS §7.2: `explore: ` before what a subagent asked for; nothing for the session's own.
fn asker(request: &hae_protocol::PermissionRequest) -> String {
    let child = request.child.as_ref();
    child.map_or_else(String::new, |c| format!("{}: ", visible(&c.agent)))
}

async fn shutdown(ops: tokio::sync::mpsc::Sender<Op>, task: tokio::task::JoinHandle<()>) {
    let _ = ops.send(Op::Shutdown).await;
    drop(ops);
    if tokio::time::timeout(SHUTDOWN_GRACE, task).await.is_err() {
        tracing::warn!("engine did not stop within {SHUTDOWN_GRACE:?}");
    }
    // Background jobs started by `bash` would otherwise outlive hae.
    hae_tools::builtin::stop_background_jobs().await;
}

/// Append to `<state_dir>/log/hae.log`, filtered by `HAE_LOG` (default `info`). Best effort:
/// without a writable state dir nothing is logged. Never logs to stderr (the TUI owns it).
fn init_logging() {
    let Some(dir) = hae_config::state_dir().map(|d| d.join("log")) else {
        return;
    };
    let file = std::fs::create_dir_all(&dir).and_then(|()| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("hae.log"))
    });
    if let Ok(file) = file {
        let filter = hae_config::legacy::process_env()
            .get("HAE_LOG")
            .and_then(|f| tracing_subscriber::EnvFilter::try_new(f).ok())
            .unwrap_or_else(|| tracing_subscriber::EnvFilter::new("info"));
        // FR2 (R11), T56-006: at `trace` these crates log every frame whole (a `setup/key_set`
        // request, an `initialize` token, a request's headers). A second filter on the layer, not a
        // directive of the person's filter (a module's directive, `tungstenite::protocol=trace`,
        // would be more specific than a crate's cap): never below info, whatever HAE_LOG names.
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;
        let layer = tracing_subscriber::fmt::layer()
            .with_writer(Mutex::new(file))
            .with_ansi(false)
            .with_filter(filter)
            .with_filter(tracing_subscriber::filter::filter_fn(|m| {
                frame_logging_allowed(m.target(), *m.level())
            }));
        let _ = tracing_subscriber::registry().with(layer).try_init();
    }
}

/// The crates that can print a whole frame, and any module of them.
const FRAME_CRATES: [&str; 6] = [
    "tungstenite",
    "tokio_tungstenite",
    "h2",
    "hyper",
    "hyper_util",
    "reqwest",
];

/// False for an event below `info` from a crate of [`FRAME_CRATES`] (or a module of one).
fn frame_logging_allowed(target: &str, level: tracing::Level) -> bool {
    level <= tracing::Level::INFO
        || !FRAME_CRATES.iter().any(|c| {
            target
                .strip_prefix(c)
                .is_some_and(|r| r.is_empty() || r.starts_with("::"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_crates_are_capped_at_info_whatever_the_target() {
        use tracing::Level;
        for t in [
            "tungstenite::protocol",
            "hyper::proto::h1",
            "reqwest",
            "h2::codec::framed_read",
        ] {
            assert!(!frame_logging_allowed(t, Level::TRACE), "{t}");
            assert!(!frame_logging_allowed(t, Level::DEBUG), "{t}");
            assert!(frame_logging_allowed(t, Level::INFO), "{t}");
        }
        assert!(frame_logging_allowed("hae_core::run", Level::TRACE));
        assert!(frame_logging_allowed("hyperfoo", Level::TRACE));
    }

    /// T50-002: a FIFO or a link to a device is "no branch", and the read does not block.
    #[cfg(unix)]
    #[test]
    fn head_is_read_only_from_a_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let head = dir.path().join("HEAD");
        std::fs::write(&head, "ref: refs/heads/main\n").unwrap();
        assert_eq!(read_head(&head).as_deref(), Some("ref: refs/heads/main\n"));
        let fifo = dir.path().join("FIFO");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(read_head(&fifo), None);
        let zero = dir.path().join("ZERO");
        std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
        assert_eq!(read_head(&zero), None);
        std::fs::write(&head, "x".repeat(10_000)).unwrap();
        assert_eq!(read_head(&head).unwrap().len(), 256);
    }

    #[test]
    fn days_ago_in_words() {
        let day = 86_400;
        assert_eq!(days_ago(10 * day + 5, 10 * day), "today");
        assert_eq!(days_ago(10 * day + 5, 9 * day + 80_000), "yesterday");
        assert_eq!(days_ago(10 * day, 6 * day), "4 days ago");
        // a clock behind the file says today, never a negative count
        assert_eq!(days_ago(day, 3 * day), "today");
    }

    /// The TUI's popup rows the host's catalog gives (`hae_host::slash_commands`, UI1b).
    fn popup_rows(loaded: &hae_config::LoadedConfig, learn: bool) -> Vec<hae_tui::CommandInfo> {
        hae_host::slash_commands(loaded, &hae_tui::builtin_commands(), learn)
            .iter()
            .map(Into::into)
            .collect()
    }

    /// T40-009: a stderr note keeps its line breaks, every other control, escape and bidi mark
    /// is shown escaped.
    #[test]
    fn a_task_call_in_another_case_gets_its_label() {
        for name in ["task", "Task"] {
            let call = hae_protocol::ToolCall {
                id: "c1".into(),
                name: name.into(),
                arguments: r#"{"description": "map it"}"#.into(),
            };
            let mut labels = std::collections::HashMap::new();
            super::child_lines(&AgentEvent::ToolCallStarted { call }, &mut labels);
            assert_eq!(labels["c1"], "map it", "{name}");
        }
    }

    #[test]
    fn note_escapes_controls_and_keeps_lines() {
        assert_eq!(
            note("error[E1]: x\u{1b}[2J\n  --> a.rs\u{7}\r\nok\u{202e}"),
            "error[E1]: x\\u{1b}[2J\n  --> a.rs\\u{7}\nok\\u{202e}"
        );
        assert_eq!(note("\u{1b}]52;c;aGk=\u{7}"), "\\u{1b}]52;c;aGk=\\u{7}");
        assert_eq!(note("plain line"), "plain line");
    }

    /// v0.2.1 §B4: root needs exactly `IS_SANDBOX=1`; outside git always refused; no root check
    /// without an effective uid (Windows).
    #[test]
    fn yolo_refusal_root_sandbox_and_git() {
        let root = Some("--yolo as root needs IS_SANDBOX=1 (a container)");
        let git = Some("--yolo needs a git repository, so its changes can be reviewed and undone");
        assert_eq!(yolo_refusal(Some(0), None, true), root);
        assert_eq!(yolo_refusal(Some(0), Some(""), true), root);
        assert_eq!(yolo_refusal(Some(0), Some("true"), true), root);
        assert_eq!(yolo_refusal(Some(0), Some("0"), true), root);
        assert_eq!(yolo_refusal(Some(0), Some("1"), true), None);
        assert_eq!(yolo_refusal(Some(0), Some("1"), false), git);
        assert_eq!(yolo_refusal(Some(501), None, true), None);
        assert_eq!(yolo_refusal(Some(501), Some("1"), false), git);
        assert_eq!(yolo_refusal(Some(501), None, false), git);
        assert_eq!(yolo_refusal(None, None, true), None);
    }

    /// `hae run --yolo`, `hae --yolo run` (refused in `run`) and `--yolo --permission-mode`
    /// are usage errors; nothing but the flag sets `yolo`.
    #[test]
    fn yolo_only_from_the_top_level_flag() {
        assert!(Cli::try_parse_from(["hae", "run", "--yolo", "x"]).is_err());
        assert!(Cli::try_parse_from(["hae", "--yolo", "--permission-mode", "auto"]).is_err());
        assert!(Cli::try_parse_from(["hae", "--permission-mode", "yolo"]).is_err());
        assert!(
            Cli::try_parse_from(["hae", "--yolo", "run", "x"])
                .unwrap()
                .yolo
        );
        assert!(Cli::try_parse_from(["hae", "--yolo"]).unwrap().yolo);
        assert!(!Cli::try_parse_from(["hae"]).unwrap().yolo);
    }

    /// Start-mode precedence (v0.2.1 §B4) over configs from every layer: `tui.permission_mode`
    /// only from non-project layers and only in the TUI, `yolo` in any layer (with
    /// `IS_SANDBOX=1` set) warned and dropped, `default_agent: plan` is plan mode.
    #[test]
    fn permission_mode_start_precedence() {
        use PermissionMode::*;
        let dir = tempfile::tempdir().unwrap();
        let (global, project) = (dir.path().join("global"), dir.path().join("project"));
        std::fs::create_dir_all(&global).unwrap();
        std::fs::create_dir_all(project.join(".git")).unwrap();
        let load = |global_file: Option<&str>, project_file: Option<&str>, env: &[(&str, &str)]| {
            let write = |path: std::path::PathBuf, text: Option<&str>| match text {
                Some(text) => std::fs::write(path, text).unwrap(),
                None => {
                    let _ = std::fs::remove_file(path);
                }
            };
            write(global.join("hae.jsonc"), global_file);
            write(project.join("hae.jsonc"), project_file);
            hae_config::load(&hae_config::LoadOptions {
                cwd: project.clone(),
                global_dir: Some(global.clone()),
                env: env
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                ..hae_config::LoadOptions::default()
            })
            .unwrap()
        };
        let mode = |loaded: &hae_config::LoadedConfig, flag, yolo, headless| {
            start_mode(flag, yolo, &loaded.config, headless)
        };
        let warned = |loaded: &hae_config::LoadedConfig, text: &str| {
            loaded.warnings.iter().any(|w| w.contains(text))
        };

        let none = load(None, None, &[]);
        assert_eq!(mode(&none, None, false, false), Manual);
        assert_eq!(mode(&none, None, false, true), Auto);
        assert_eq!(
            mode(&none, Some(ModeArg::AcceptEdits), false, true),
            AcceptEdits
        );
        assert_eq!(mode(&none, None, true, false), Yolo);

        let user = r#"{"tui": {"permission_mode": "accept-edits"}}"#;
        for loaded in [
            load(Some(user), None, &[]),
            load(None, None, &[("HAE_CONFIG_CONTENT", user)]),
        ] {
            assert_eq!(mode(&loaded, None, false, false), AcceptEdits);
            assert_eq!(mode(&loaded, Some(ModeArg::Plan), false, false), Plan);
            assert_eq!(mode(&loaded, None, true, false), Yolo);
            // A script must not change behaviour because of an interactive preference.
            assert_eq!(mode(&loaded, None, false, true), Auto);
        }

        let project_mode = load(None, Some(r#"{"tui": {"permission_mode": "auto"}}"#), &[]);
        assert!(warned(
            &project_mode,
            "tui.permission_mode from a project config is ignored"
        ));
        assert_eq!(mode(&project_mode, None, false, false), Manual);

        let yolo = r#"{"tui": {"permission_mode": "yolo"}}"#;
        let hae_config = dir.path().join("hae-config.jsonc");
        std::fs::write(&hae_config, yolo).unwrap();
        let hae_config = hae_config.display().to_string();
        let sandbox = ("IS_SANDBOX", "1");
        for loaded in [
            load(Some(yolo), None, &[sandbox]),
            load(None, None, &[sandbox, ("HAE_CONFIG_CONTENT", yolo)]),
            load(None, None, &[sandbox, ("HAE_CONFIG", &hae_config)]),
            load(None, Some(yolo), &[sandbox]),
        ] {
            assert!(
                warned(
                    &loaded,
                    "tui.permission_mode: yolo is only reachable with hae --yolo"
                ) || warned(&loaded, "from a project config is ignored"),
                "{:?}",
                loaded.warnings
            );
            for headless in [false, true] {
                assert_ne!(mode(&loaded, None, false, headless), Yolo);
            }
        }

        let plan_agent = load(Some(r#"{"default_agent": "plan"}"#), None, &[]);
        assert_eq!(mode(&plan_agent, None, false, true), Plan);
        assert_eq!(mode(&plan_agent, Some(ModeArg::Auto), false, false), Plan);
        // A project's `default_agent` is dropped, so it cannot select plan mode either.
        let project_agent = load(None, Some(r#"{"default_agent": "plan"}"#), &[]);
        assert_eq!(mode(&project_agent, None, false, true), Auto);
    }

    /// The popup rows from a user and a project layer: descriptions, `$ARGUMENTS`/`$n` hints,
    /// the project mark, and core's `learn` hidden when its agent is disabled.
    #[test]
    fn slash_popup_commands_come_from_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let (global, project) = (dir.path().join("global"), dir.path().join("project"));
        std::fs::create_dir_all(&global).unwrap();
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::write(
            global.join("hae.jsonc"),
            r#"{"command": {"explain": {"template": "explain $1", "description": "explain a file"},
                "fmt": {"template": "format"}}}"#,
        )
        .unwrap();
        std::fs::write(
            project.join("hae.jsonc"),
            r#"{"command": {"log": {"template": "show the log"}}}"#,
        )
        .unwrap();
        let load = |env: &[(&str, &str)]| {
            hae_config::load(&hae_config::LoadOptions {
                cwd: project.clone(),
                global_dir: Some(global.clone()),
                env: env
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                ..hae_config::LoadOptions::default()
            })
            .unwrap()
        };
        let loaded = load(&[]);
        let learn = hae_core::resolve_agents(&loaded.config)
            .unwrap()
            .0
            .contains_key("learn");
        let rows = popup_rows(&loaded, learn);
        let row = |name: &str| rows.iter().find(|c| c.name == name).cloned();
        let info = |name: &str, description: &str, takes_args, project| hae_tui::CommandInfo {
            name: name.into(),
            description: description.into(),
            takes_args,
            project,
            snippet: false,
        };
        assert_eq!(
            row("explain"),
            Some(info("explain", "explain a file", true, false))
        );
        assert_eq!(
            row("fmt"),
            Some(info("fmt", "custom command", false, false))
        );
        assert_eq!(row("log"), Some(info("log", "custom command", false, true)));
        assert!(row("learn").is_some());

        let loaded = load(&[(
            "HAE_CONFIG_CONTENT",
            r#"{"agent": {"learn": {"disable": true}}}"#,
        )]);
        let learn = hae_core::resolve_agents(&loaded.config)
            .unwrap()
            .0
            .contains_key("learn");
        assert!(!learn);
        assert!(popup_rows(&loaded, learn).iter().all(|c| c.name != "learn"));
    }

    /// SK4: skills after the commands, with their `argument-hint`; the project's marked; never
    /// under a built-in's or a command's name; not `user-invocable: false` or not ready.
    #[test]
    fn slash_popup_lists_usable_skills() {
        let dir = tempfile::tempdir().unwrap();
        let (global, project) = (dir.path().join("global"), dir.path().join("project"));
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::create_dir_all(&global).unwrap();
        std::fs::write(
            global.join("hae.jsonc"),
            r#"{"command": {"fmt": {"template": "format"}}}"#,
        )
        .unwrap();
        let skill = |root: &std::path::Path, name: &str, front: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\ndescription: {name} skill\n{front}---\nbody\n"),
            )
            .unwrap();
        };
        let user = global.join("skills");
        skill(&user, "quotes", "argument-hint: \"[ticker]\"\n");
        skill(&user, "help", "");
        skill(&user, "fmt", "");
        skill(&user, "hidden", "user-invocable: false\n");
        skill(
            &user,
            "needy",
            "prerequisites:\n  commands: [hae-no-such-command]\n",
        );
        skill(&project.join(".hae/skills"), "local", "");
        let loaded = hae_config::load(&hae_config::LoadOptions {
            cwd: project.clone(),
            global_dir: Some(global.clone()),
            ..hae_config::LoadOptions::default()
        })
        .unwrap();
        let rows = popup_rows(&loaded, false);
        let row = |name: &str| rows.iter().find(|c| c.name == name).cloned();
        assert_eq!(
            row("quotes"),
            Some(hae_tui::CommandInfo {
                name: "quotes".into(),
                description: "[ticker]  quotes skill".into(),
                takes_args: true,
                project: false,
                snippet: false,
            })
        );
        assert!(row("local").is_some_and(|r| r.project && !r.takes_args));
        assert_eq!(row("fmt").unwrap().description, "custom command");
        for name in ["help", "hidden", "needy"] {
            assert!(row(name).is_none(), "{name}");
        }
    }
}
