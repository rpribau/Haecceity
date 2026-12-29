//! The engine's built-in slash commands: one file per command (its [`CommandDef`] and its
//! handler), registered by one line in [`BUILTINS`]. `Op::Command` runs a handler against a
//! [`CommandCtx`] and answers with exactly one `AgentEvent::CommandReply`. Recipe for a new
//! command: `docs/design/notes/CMD-P0.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hae_config::LoadedConfig;
use hae_protocol::commands::{self as cmd, Busy, CommandDef, ReplyFormat, Run};
use hae_protocol::{AgentEvent, McpStatus, Op, PermissionMode, Usage, Verdict};

use hae_mcp::McpManager;

use crate::permission::ModeCell;
use crate::session::{Session, SessionStore};

mod agents;
mod attach;
mod branch;
mod card;
mod config;
mod context;
mod diff;
pub(crate) use diff::{env_files_git_keeps, is_blob};
mod directive;
mod doctor;
mod effort;
mod export;
pub(crate) mod finish;
mod help;
mod hooks;
mod init;
mod kanban;
mod knowledge;
mod learn;
pub mod mcp;
mod memory;
mod mode;
mod new;
mod note;
mod ontology;
mod permissions;
mod plan;
mod plugins;
mod pwd;
mod rename;
mod resume;
mod review;
mod search;
mod security_review;
mod skill;
pub(crate) mod skills;
mod snippet;
mod status;
pub(crate) mod task;
mod team;
mod tools;
mod trace;
mod usage;
mod version;
pub mod web;

pub use config::{mcp_line, safe_url, scrub, secrets_of, sign_in_secrets};
pub use knowledge::me_lines;
pub use ontology::{accepts, known_topic, proposal};
pub use version::version_lines;

/// The registration list: one line per command file, sorted by name.
const BUILTINS: &[Builtin] = &[
    agents::COMMAND,
    attach::COMMAND,
    branch::COMMAND,
    card::COMMAND,
    config::COMMAND,
    context::COMMAND,
    diff::COMMAND,
    directive::COMMAND,
    doctor::COMMAND,
    effort::COMMAND,
    export::COMMAND,
    help::COMMAND,
    hooks::COMMAND,
    init::COMMAND,
    kanban::COMMAND,
    knowledge::COMMAND,
    learn::COMMAND,
    mcp::COMMAND,
    memory::COMMAND,
    mode::COMMAND,
    new::COMMAND,
    note::COMMAND,
    ontology::COMMAND,
    permissions::COMMAND,
    plan::COMMAND,
    plugins::COMMAND,
    pwd::COMMAND,
    rename::COMMAND,
    resume::COMMAND,
    review::COMMAND,
    search::COMMAND,
    security_review::COMMAND,
    skill::COMMAND,
    skills::COMMAND,
    snippet::COMMAND,
    status::COMMAND,
    task::COMMAND,
    team::COMMAND,
    tools::COMMAND,
    trace::COMMAND,
    usage::COMMAND,
    version::COMMAND,
    web::COMMAND,
];

/// What a handler answers with; the engine wraps it in `AgentEvent::CommandReply`.
pub(crate) type Handler = fn(&CommandCtx, &str) -> Result<Reply, String>;

pub(crate) struct Builtin {
    pub(crate) def: CommandDef,
    /// `Some` exactly for `Run::Engine` (a test checks it).
    pub(crate) run: Option<Handler>,
}

/// The text (and optional structured data) of a reply.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reply {
    pub(crate) text: String,
    pub(crate) format: ReplyFormat,
    pub(crate) data: serde_json::Value,
    /// Ops the engine runs after the reply, as if the front end had sent them (`/mode plan` →
    /// `SetMode`): a state change keeps its own typed op and its checks.
    pub(crate) ops: Vec<Op>,
}

impl Reply {
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            format: ReplyFormat::Plain,
            data: serde_json::Value::Null,
            ops: Vec::new(),
        }
    }

    pub(crate) fn then(mut self, op: Op) -> Self {
        self.ops.push(op);
        self
    }

    pub(crate) fn with_data(mut self, data: serde_json::Value) -> Self {
        self.data = data;
        self
    }
}

/// Everything a handler may read. Shared by the engine (commands that wait for a turn) and the
/// op router (`Busy::Now`, answered while a turn runs), so it holds no engine borrow.
#[derive(Clone)]
pub(crate) struct CommandCtx {
    /// Every built-in: core's and the front end's (`EngineDeps::commands`).
    pub(crate) builtins: Vec<CommandDef>,
    /// The config as loaded, less the project commands a built-in name keeps out.
    pub(crate) loaded: LoadedConfig,
    pub(crate) cwd: PathBuf,
    /// The live permission mode (`Op::SetMode` changes it at once).
    pub(crate) mode: ModeCell,
    /// `EngineDeps::yolo`: `/mode yolo` is refused without it.
    pub(crate) yolo: bool,
    /// Where the session is saved after every step (`/usage`, `/export` read it).
    pub(crate) store: Option<SessionStore>,
    pub(crate) live: Live,
    /// The engine's running MCP managers (MC3: `/mcp` lists them; actions touch only these).
    pub(crate) mcp: Arc<Mutex<Vec<McpManager>>>,
    /// The knowledge core (`/knowledge`); `None` when it is off or its store did not open.
    pub(crate) knowledge: Option<Arc<crate::knowledge::KnowledgeCore>>,
    /// TK4: the team (`/team`, `/card`, `/kanban`, `/ontology`, `/directive`); `None` without one.
    pub(crate) team: Option<Arc<crate::team::TeamCore>>,
    /// S2: `/config set` may write your config: a person drives this engine (the TUI, a slot of
    /// `hae serve`; `EngineDeps::trust_screen`). False for `hae run` and auto slots.
    pub(crate) config_write: bool,
    /// `EngineDeps::snippet_ask`.
    pub(crate) snippet_ask: bool,
    /// `EngineDeps::config_reload`: how to load the config files again, so `/config` shows what
    /// they say now beside what this chat loaded (UID-W7).
    pub(crate) reload: Option<hae_config::LoadOptions>,
    /// WE12: the process's web engine (`/web`); `None` when the engine has none.
    pub(crate) web: Option<Arc<crate::web::WebStack>>,
    /// CH7: where `/knowledge forget` deletes beside the data folder (spill, state).
    pub(crate) forget: crate::chat_forget::Places,
}

/// `/knowledge` and `Op::KnowledgeRebuild` without a core.
pub(crate) const KNOWLEDGE_OFF: &str = "the knowledge core is off (turned off in Settings › Knowledge \
     and chats of the web page, or its store could not be opened: see the log)";

/// `/memory approve <n>`: the engine re-reads the memory files into the knowledge core after it.
pub(crate) fn memory_approved(name: &str, args: &str) -> bool {
    memory::COMMAND.def.answers_to(name) && args.split_whitespace().next() == Some("approve")
}

/// Session state as the events report it: updated from every event the engine emits.
#[derive(Debug, Clone, Default)]
pub(crate) struct Live {
    pub(crate) session_id: String,
    pub(crate) agent: String,
    pub(crate) model: String,
    pub(crate) thinking: bool,
    pub(crate) reasoning_budget: Option<u32>,
    /// The last step's usage and the model's window.
    pub(crate) usage: Usage,
    pub(crate) context_window: u64,
    pub(crate) mcp: BTreeMap<String, McpStatus>,
    pub(crate) verdict: Option<Verdict>,
    /// `(file, unified diff)` of every successful edit tool call, for `/diff session`.
    pub(crate) edits: Vec<(String, String)>,
    /// Installed skill id → approved for its files now; set by the engine just before it
    /// answers `/skills` (no event carries it).
    pub(crate) installed_approved: BTreeMap<String, bool>,
    /// SK5: what the engine's reload just before `/skills reload` did (`Err`: nothing changed).
    pub(crate) skills_reload: Option<Result<String, String>>,
}

impl Live {
    pub(crate) fn observe(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::SessionStarted {
                session_id,
                agent,
                model,
                thinking,
                reasoning_budget,
                ..
            } => {
                self.session_id.clone_from(session_id);
                self.set(agent, model, *thinking, *reasoning_budget);
            }
            AgentEvent::SettingsChanged {
                agent,
                model,
                thinking,
                reasoning_budget,
            } => self.set(agent, model, *thinking, *reasoning_budget),
            AgentEvent::UsageUpdated {
                usage,
                context_window,
            } => {
                self.usage = *usage;
                self.context_window = *context_window;
            }
            AgentEvent::McpStatusChanged { server, status } => {
                self.mcp.insert(server.clone(), status.clone());
            }
            AgentEvent::TurnVerdict { verdict } => self.verdict = Some(verdict.clone()),
            AgentEvent::ToolCallFinished {
                is_error: false,
                metadata,
                ..
            } => {
                let text = |key: &str| metadata.get(key).and_then(|v| v.as_str());
                if let (Some(file), Some(diff)) = (text("filepath"), text("diff")) {
                    self.edits.push((file.to_owned(), diff.to_owned()));
                }
            }
            // another session (CM6): nothing of the last one's steps applies
            AgentEvent::SessionLoaded { .. } => {
                self.usage = Usage::default();
                self.verdict = None;
                self.edits.clear();
            }
            _ => {}
        }
    }

    fn set(&mut self, agent: &str, model: &str, thinking: bool, budget: Option<u32>) {
        self.agent = agent.to_owned();
        self.model = model.to_owned();
        self.thinking = thinking;
        self.reasoning_budget = budget;
    }
}

/// Core's built-in commands, for the front ends' catalogs and `hae commands`.
pub fn builtin_commands() -> Vec<CommandDef> {
    BUILTINS.iter().map(|b| b.def).collect()
}

fn builtin(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.def.answers_to(name))
}

/// `Op::Command` the router answers at once, while a turn may be running.
pub(crate) fn runs_now(name: &str) -> bool {
    builtin(name).is_some_and(|b| b.def.busy == Busy::Now && b.run.is_some())
}

/// T74-001: a `Busy::Wait` command in a form the router may answer while a turn runs,
/// because a page asks for it then: it reads, or (`/config set`, the Settings Save button) writes
/// your config file only, which this chat does not read again.
pub(crate) fn reads_only(name: &str, args: &str) -> bool {
    let Some(name) = builtin(name).map(|b| b.def.name) else {
        return false;
    };
    let mut words = args.split_whitespace();
    match name {
        "config" => matches!(words.next(), None | Some("set")),
        "memory" => matches!(words.next(), None | Some("pending")),
        "mcp" => matches!(words.next(), None | Some("list")),
        // SK5: `reload` changes what the running turn reads, so it waits.
        "skills" => words.next() != Some("reload"),
        // T78-001: the Team place's reads.
        "team" => matches!(
            (words.next(), words.next()),
            (None | Some("status"), _) | (Some("triage"), None)
        ),
        "kanban" => true,
        "ontology" => words.next().is_none(),
        _ => false,
    }
}

/// T93-003: the writes of the Team place, which the router answers on their own thread, on a copy
/// of the context, beside a running turn. What each touches is locked: the team clone (git) and
/// store, the knowledge store (`/card <n>`, `--from`, publish) and the notes file (`--from`).
/// Its reads are [`reads_only`]; `team share` reads the chat and is no action of the place.
pub(crate) fn beside(name: &str, args: &str) -> bool {
    let Some(name) = builtin(name).map(|b| b.def.name) else {
        return false;
    };
    let mut words = args.split_whitespace();
    match name {
        "card" | "directive" => true,
        // AT3b: a folder's card asks the store and the disk; `find` only the engine's memory.
        "attach" => words.next() == Some("folder"),
        "ontology" => words.next().is_some(),
        "team" => match words.next() {
            Some("triage") => words.next().is_some(),
            // Every other verb, so that a mistyped one gets its usage line now (T108-008).
            Some(verb) => !matches!(verb, "share" | "status"),
            None => false,
        },
        _ => false,
    }
}

/// [`answer`] beside the engine thread. `running`: a turn is running, so this chat's work record
/// is not finished and `/team publish` of it is refused (`--view` only shows it).
pub(crate) fn answer_beside(
    ctx: &CommandCtx,
    name: &str,
    args: &str,
    running: bool,
) -> (AgentEvent, Vec<Op>) {
    let current = ctx.live.session_id.as_str();
    let words: Vec<&str> = args.split_whitespace().filter(|w| *w != "--json").collect();
    let ends = builtin(name).is_some_and(|b| b.def.name == "team")
        && (words == ["publish"] || words == ["publish", current]);
    if running
        && ends
        && refused(name, args, ctx.config_write).is_none()
        && let Some(team) = ctx.team.as_ref()
    {
        // Another chat of this folder that ended and waits is finished (T102-003).
        return match (words.len() == 1)
            .then(|| team.pending_beside(current))
            .flatten()
        {
            Some(other) => answer(ctx, name, &format!("publish {other}")),
            None => event(
                "team".to_owned(),
                Err(
                    "this chat's agent is still working, so its work record is not finished; \
                     publish when the agent has finished"
                        .into(),
                ),
            ),
        };
    }
    answer(ctx, name, args)
}

/// The canonical name of a core built-in that becomes a turn (`/learn`), for `Op::Command`.
pub(crate) fn turn_command(name: &str) -> Option<&'static str> {
    builtin(name)
        .filter(|b| b.def.run == Run::Turn)
        .map(|b| b.def.name)
}

/// A `Run::Turn` built-in's prompt from the project root, the mode and the arguments;
/// `Err` refuses the turn with that message.
type TurnPrompt = fn(&Path, PermissionMode, &str) -> Result<String, String>;

/// The prompt-template turns (CM5): command, the hidden agent it runs, its prompt.
const PROMPT_TURNS: &[(&str, &str, TurnPrompt)] = &[
    ("init", crate::agent::INIT_AGENT, init::prompt),
    ("review", crate::agent::REVIEW_AGENT, review::prompt),
    (
        "security-review",
        crate::agent::REVIEW_AGENT,
        security_review::prompt,
    ),
];

/// For a prompt-template built-in: its agent and its prompt (or the refusal). `None` for any
/// other name (`/learn` has its own path in `run.rs`).
pub(crate) fn prompt_turn(
    name: &str,
    root: &Path,
    mode: PermissionMode,
    args: &str,
) -> Option<(&'static str, Result<String, String>)> {
    let (_, agent, prompt) = PROMPT_TURNS.iter().find(|(n, ..)| *n == name)?;
    Some((agent, prompt(root, mode, args)))
}

/// What a command that reads the saved chat says in one with nothing in it yet.
pub(crate) const NO_TURN_YET: &str = "this chat has no message yet";

/// The saved session (`None` before the engine saved it, or in unit tests without a store).
pub(crate) fn saved_session(ctx: &CommandCtx) -> Result<Session, String> {
    let store = ctx.store.as_ref().ok_or("no saved session")?;
    match store.load(&ctx.live.session_id) {
        // A chat is saved with its first message (T99-005).
        Err(crate::CoreError::SessionNotFound(_)) => Err(NO_TURN_YET.to_owned()),
        other => other.map_err(|e| e.to_string()),
    }
}

/// T54-014: the engine commands that write team, config, key or forge state, or act for the
/// person: `(command, verbs)`, a verb being the start of the arguments. An engine whose process
/// carries [`hae_protocol::UNDER_SESSION`] (a `hae run`, `hae acp` or `hae serve --stdio` that a
/// session's child started) refuses them, as the CLI refuses `hae_core::PERSON_VERBS`. Like the
/// CLI's, this is the first layer only (docs/design/notes/T54B.md).
pub const PERSON_COMMANDS: &[(&str, &[&str])] = &[
    ("directive", &["new"]),
    ("card", &["close", "comment", "pin", "new"]),
    // CH4: every form of `/note` but reading (`*`, see [`person_command`]).
    ("note", &["*"]),
    (
        "team",
        &[
            "publish",
            "outbox drop",
            "withdraw",
            "mute",
            "unmute",
            "allow",
            "distrust",
            "trust",
            "triage confirm",
            "triage none",
            "share",
            // TS1 (V0.3.1 §12): starting or joining a team writes the forge and the config.
            "start",
            "join",
            // T59-004: the forge's collaborators are asked as the person.
            "people",
        ],
    ),
    (
        "ontology",
        &[
            "approve", "new", "rename", "merge", "unalias", "retire", "restore", "lock", "unlock",
            "propose", "accept", "reject",
        ],
    ),
    ("mcp", &["enable", "disable", "login"]),
    ("memory", &["approve"]),
    // T61-002: a past turn in full, as the CLI's `PERSON_VERBS` row `knowledge show turn:`.
    ("knowledge", &["purge", "forget", "show turn:"]),
    ("config", &["set"]),
    // SK5: a model must not make the session take a skill it just wrote; not an `ACTS_FOR_PERSON`
    // row, so `hae run`, `--stdio` and ACP a person started may reload.
    ("skills", &["reload"]),
    // 0.3.2 (ATTACH-STEER-IMAGES.md §8.2): a snippet is a prompt the person sends as their own.
    ("snippet", &["save", "delete"]),
];

/// The reading forms of a command whose [`PERSON_COMMANDS`] row is `*`: `/note` alone lists,
/// `/note show <id>` prints one.
const READING: &[(&str, &[&str])] = &[("note", &["show"])];

/// `[A12]` (docs/design/CHATS-IN-ONTOLOGY.md §7.2): the writing commands that run only where a
/// person drives the engine (`CommandCtx::config_write`: the TUI, a paired page's slot; never
/// `hae run`, `--auto`, an auto slot, `serve --stdio` or ACP), and that `hae serve` takes only
/// from a connection passing `gate::config_write`. Each is also a [`PERSON_COMMANDS`] row (the
/// refusal under a session's mark). Final: CH7 (`forget`) and CH8 (`share`) add no name.
pub const ACTS_FOR_PERSON: &[(&str, &[&str])] = &[
    ("config", &["set"]),
    ("note", &["*"]),
    ("card", &["new"]),
    ("team", &["share", "start", "join", "people"]),
    ("knowledge", &["forget", "show turn:"]),
    ("snippet", &["save", "delete"]),
];

/// `/<name> <args>` (a name or an alias) is one of [`ACTS_FOR_PERSON`].
pub fn acts_for_person(name: &str, args: &str) -> bool {
    builtin(name).is_some_and(|b| in_table(ACTS_FOR_PERSON, b.def.name, args))
}

fn in_table(table: &[(&str, &[&str])], name: &str, args: &str) -> bool {
    let words: Vec<&str> = args.split_whitespace().collect();
    table.iter().any(|(command, verbs)| {
        *command == name
            && verbs.iter().any(|verb| match *verb {
                "*" => words.first().is_some_and(|first| {
                    !READING
                        .iter()
                        .any(|(c, reads)| *c == name && reads.contains(first))
                }),
                verb => {
                    // A last word ending in `:` is a prefix (`show turn:<chat>/<n>`).
                    let verb: Vec<&str> = verb.split(' ').collect();
                    let (last, init) = verb.split_last().unwrap_or((&"", &[]));
                    words.len() > init.len()
                        && words.starts_with(init)
                        && match last.ends_with(':') {
                            true => words[init.len()].starts_with(last),
                            false => words[init.len()] == *last,
                        }
                }
            })
    })
}

/// `/<name> <args>` is one of [`PERSON_COMMANDS`]. A verb `*` is any arguments but the
/// command's reading forms ([`READING`]); no arguments is reading.
pub fn person_command(name: &str, args: &str) -> bool {
    in_table(PERSON_COMMANDS, name, args)
}

/// `/<name> <args>` is a [`PERSON_COMMANDS`] row and a session's child runs this engine: refused.
pub(crate) fn refused_under_session(name: &str, args: &str) -> bool {
    builtin(name).is_some_and(|b| person_command(b.def.name, args))
        && std::env::var_os(hae_protocol::UNDER_SESSION).is_some()
}

/// The person gates of [`answer`]: the refusal, when `name args` may not run here.
pub(crate) fn refused(name: &str, args: &str, config_write: bool) -> Option<(AgentEvent, Vec<Op>)> {
    let canonical = builtin(name).map(|b| b.def.name);
    if let Some(command) = canonical
        && refused_under_session(command, args)
    {
        return Some(event(
            command.to_owned(),
            Err(format!(
                "/{command} {} acts for you, and a Haecceity session started this engine; run \
                 it in your own terminal or on your paired page",
                args.split_whitespace().next().unwrap_or_default()
            )),
        ));
    }
    // `[A12]`: a writing command needs a person at this engine's front end.
    if let Some(command) = canonical
        && acts_for_person(command, args)
        && !config_write
    {
        return Some(event(
            command.to_owned(),
            Err(format!(
                "/{command} {} acts for you, so only a person can use it: in the terminal or on \
                 the paired web page (not hae run, an editor, an automatic slot or a model)",
                args.split_whitespace().next().unwrap_or_default()
            )),
        ));
    }
    None
}

/// The one reply to `Op::Command { name, args }`, and the ops it asks the engine to run next.
pub(crate) fn answer(ctx: &CommandCtx, name: &str, args: &str) -> (AgentEvent, Vec<Op>) {
    if let Some(refused) = refused(name, args, ctx.config_write) {
        return refused;
    }
    let (shown, result) = match builtin(name) {
        Some(Builtin {
            def,
            run: Some(run),
        }) => {
            // T99-004: `--json` where the command offers it prints its data, as `hae run` shows
            // only the text. A front end with a view reads the data anyway.
            let json =
                def.args.contains("--json") && args.split_whitespace().any(|w| w == "--json");
            let result = run(ctx, args).map(|mut reply| {
                if json && !reply.data.is_null() {
                    reply.text = serde_json::to_string_pretty(&reply.data).unwrap_or(reply.text);
                }
                reply
            });
            (def.name.to_owned(), result)
        }
        _ => match cmd::find(&ctx.builtins, name) {
            Some(def) => (
                def.name.to_owned(),
                Err(format!("/{} is not available here", def.name)),
            ),
            None => (name.to_owned(), Err(unknown(ctx, name))),
        },
    };
    event(shown, result)
}

/// The `CommandReply` of `result` under the name `shown`, and the reply's follow-up ops.
pub(crate) fn event(shown: String, result: Result<Reply, String>) -> (AgentEvent, Vec<Op>) {
    let (reply, is_error) = match result {
        Ok(reply) => (reply, false),
        Err(message) => (Reply::plain(message), true),
    };
    let event = AgentEvent::CommandReply {
        name: shown,
        format: reply.format,
        text: reply.text,
        is_error,
        data: reply.data,
    };
    (event, reply.ops)
}

/// `unknown command /x` with up to three close names (built-ins and custom commands).
pub(crate) fn unknown(ctx: &CommandCtx, name: &str) -> String {
    let names = ctx
        .builtins
        .iter()
        .filter(|d| !d.hidden)
        .map(|d| d.name)
        .chain(ctx.loaded.config.command.keys().map(String::as_str));
    cmd::unknown_message(name, &cmd::suggest(names, name))
}

/// Drop the project commands a built-in name (or alias) keeps out, with the loader's warning
/// (T30-007 for every registry name); `loaded.project_commands` is left as is.
pub(crate) fn drop_reserved(
    loaded: &mut LoadedConfig,
    builtins: &[CommandDef],
    warnings: &mut Vec<String>,
) {
    let reserved: Vec<String> = loaded
        .config
        .command
        .keys()
        .filter(|name| loaded.project_commands.contains(*name))
        .filter(|name| cmd::shadowed(builtins, name).is_some())
        .cloned()
        .collect();
    for name in reserved {
        loaded.config.command.remove(&name);
        let builtin = cmd::shadowed(builtins, &name).map_or("", |d| d.name);
        warnings.push(if cmd::find(builtins, &name).is_some() {
            format!("project command {name} is built in; the project command is ignored")
        } else {
            // T42-009: a look-alike of a built-in would take the Enter of the built-in's name
            format!(
                "project command {} looks like the built-in /{builtin}; the project command is ignored",
                hae_protocol::visible(&name)
            )
        });
    }
    // 0.3.2: a built-in's name wins over a snippet's, whoever wrote the file.
    loaded.config.command.retain(|name, command| {
        let hidden = cmd::shadowed(builtins, name).filter(|_| command.snippet);
        warnings.extend(hidden.map(|d| {
            format!(
                "snippet {name} is hidden: /{} is a command, and the command wins",
                d.name
            )
        }));
        hidden.is_none()
    });
    // SUBAGENTS `[B19]`: the person's own `task` command takes `/task`; said once at start.
    if loaded.config.command.contains_key(task::NAME) {
        warnings.push(
            "command task of your config runs instead of the built-in /task; rename it to use \
             /task"
                .to_owned(),
        );
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Arc, Mutex};

    use hae_protocol::PermissionMode;

    use super::*;

    /// A context with core's built-ins, an empty config rooted at `/project`, mode manual.
    pub(crate) fn ctx() -> CommandCtx {
        let loaded = LoadedConfig {
            project_root: "/project".into(),
            ..LoadedConfig::default()
        };
        CommandCtx {
            builtins: builtin_commands(),
            loaded,
            cwd: "/project/src".into(),
            mode: Arc::new(Mutex::new(PermissionMode::Manual)),
            yolo: false,
            store: None,
            live: Live::default(),
            mcp: Arc::default(),
            knowledge: None,
            team: None,
            config_write: false,
            snippet_ask: false,
            reload: None,
            web: None,
            forget: Default::default(),
        }
    }

    /// `/name args` answered against `ctx`: `(text, is_error)`.
    pub(crate) fn reply(ctx: &CommandCtx, line: &str) -> (String, bool) {
        let (text, error, _) = full(ctx, line);
        (text, error)
    }

    /// `/name args` answered against `ctx`: `(text, is_error, ops)`.
    pub(crate) fn full(ctx: &CommandCtx, line: &str) -> (String, bool, Vec<Op>) {
        let (name, args) = cmd::parse_slash(line).expect("a slash command");
        match answer(ctx, name, args) {
            (AgentEvent::CommandReply { text, is_error, .. }, ops) => (text, is_error, ops),
            other => panic!("{other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    /// sync-PRE4: T74-001 answers `/skills` while a turn runs; SK5's `reload` waits for it.
    #[test]
    fn skills_reload_is_not_a_read() {
        assert!(super::reads_only("skills", ""));
        assert!(super::reads_only("skills", "info x"));
        assert!(!super::reads_only("skills", "reload"));
    }

    use super::test_support::{ctx, reply};
    use super::*;

    #[test]
    fn every_engine_command_has_a_handler_and_names_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for b in BUILTINS {
            assert_eq!(b.run.is_some(), b.def.run == Run::Engine, "{}", b.def.name);
            for name in std::iter::once(b.def.name).chain(b.def.aliases.iter().copied()) {
                assert_eq!(cmd::normalize(name), name, "not normalised: {name}");
                assert!(seen.insert(name), "duplicate name {name}");
            }
            assert!(!b.def.summary.is_empty(), "{}", b.def.name);
        }
        let names: Vec<_> = BUILTINS.iter().map(|b| b.def.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "keep BUILTINS sorted by name");
    }

    /// T107-004: every verb `/ontology` lists is a person's: one added to the command and not to
    /// the table would be the agent's to run.
    #[test]
    fn every_ontology_verb_is_a_persons() {
        let args = builtin("ontology").unwrap().def.args;
        let verbs: Vec<&str> = (args.trim_matches(['[', ']']).split(" | "))
            .flat_map(|form| form.split(' ').next().unwrap_or("").split('|'))
            .filter(|v| !v.starts_with("--"))
            .collect();
        assert!(verbs.len() > 10 && verbs.contains(&"unalias"), "{verbs:?}");
        for verb in verbs {
            assert!(person_command("ontology", &format!("{verb} x")), "{verb}");
        }
    }

    /// `[A12]` (CH4): the writing commands of chats are person-only and need a person at the
    /// engine; their reading forms are neither; every `ACTS_FOR_PERSON` row is a
    /// `PERSON_COMMANDS` row.
    #[test]
    fn acts_for_person_is_the_writing_forms_only() {
        for (name, args) in [
            ("note", "Retry three times"),
            ("note", "turn 2 x"),
            ("note", "keep decision:x"),
            ("note", "drop 019b"),
            ("Note", "x"),
            ("card", "new A title"),
            ("team", "share note 019b"),
            ("team", "start https://github.com/acme/t --plan"),
            ("team", "join https://github.com/acme/t --confirm sha256:00"),
            ("team", "people --forge"),
            ("team", "people --json --forge"),
            ("knowledge", "forget ses_1"),
            // T61-002
            ("knowledge", "show turn:ses_1/1"),
            ("config", "set model x"),
        ] {
            assert!(acts_for_person(name, args), "/{name} {args}");
            let canonical = builtin(name).unwrap().def.name;
            assert!(person_command(canonical, args), "/{name} {args}");
        }
        for (name, args) in [
            ("note", ""),
            ("note", "show 019b"),
            ("card", ""),
            ("card", "4"),
            ("team", ""),
            ("knowledge", "find x"),
            ("knowledge", "show src/main.rs"),
            ("knowledge", "show turn"),
            ("config", ""),
        ] {
            assert!(!acts_for_person(name, args), "/{name} {args}");
        }
        assert!(!person_command("note", "show 019b") && !person_command("note", ""));
        for (command, verbs) in ACTS_FOR_PERSON {
            for verb in *verbs {
                let args = if *verb == "*" { "x" } else { verb };
                assert!(person_command(command, args), "/{command} {verb}");
            }
        }
        // The engine's gate: no person at the front end, no write; reading still answers.
        let ctx = ctx();
        let (text, error) = reply(&ctx, "/card new A title");
        assert!(error && text.contains("only a person can use it"), "{text}");
        for line in [
            "/team start https://github.com/acme/t --plan",
            "/team join https://github.com/acme/t --confirm sha256:00",
        ] {
            let (text, error) = reply(&ctx, line);
            assert!(
                error && text.contains("only a person can use it"),
                "{line}: {text}"
            );
        }
    }

    /// SK5: `/skills reload` is a person's command (refused under a session's mark) but not an
    /// `ACTS_FOR_PERSON` one (`hae run`, `--stdio` and ACP a person started may reload); the
    /// reading forms are neither. Without an engine's reload the handler says so.
    #[test]
    fn skills_reload_is_a_person_command_only() {
        assert!(person_command("skills", "reload"));
        assert!(!acts_for_person("skills", "reload"));
        for args in ["", "list", "info reload"] {
            assert!(!person_command("skills", args), "/skills {args}");
        }
        let (text, error) = reply(&ctx(), "/skills reload");
        assert!(error && text.contains("needs a running engine"), "{text}");
    }

    #[test]
    fn unknown_names_answer_one_error_with_suggestions() {
        let ctx = ctx();
        let (text, error) = reply(&ctx, "/verison");
        assert!(error);
        assert!(text.starts_with("unknown command /verison; did you mean /version?"));
        // a Turn built-in is not answered by Op::Command's handler path
        assert!(reply(&ctx, "/learn").1);
    }

    #[test]
    fn live_follows_the_events() {
        let mut live = Live::default();
        live.observe(&AgentEvent::SessionStarted {
            protocol_version: 5,
            session_id: "ses".into(),
            agent: "build".into(),
            model: "m".into(),
            thinking: true,
            reasoning_budget: None,
        });
        live.observe(&AgentEvent::McpStatusChanged {
            server: "fs".into(),
            status: McpStatus::Connecting,
        });
        live.observe(&AgentEvent::UsageUpdated {
            usage: Usage {
                prompt_tokens: 7,
                ..Usage::default()
            },
            context_window: 100,
        });
        assert_eq!(
            (live.session_id.as_str(), live.agent.as_str(), live.thinking),
            ("ses", "build", true)
        );
        assert_eq!((live.usage.prompt_tokens, live.context_window), (7, 100));
        assert_eq!(live.mcp["fs"], McpStatus::Connecting);
    }

    #[test]
    fn project_look_alikes_of_built_ins_are_dropped_with_a_warning() {
        let mut loaded = LoadedConfig::default();
        for name in ["trust_", "mcp-", "re_view", "review-pr", "mine_"] {
            loaded.config.command.insert(
                name.into(),
                serde_json::from_value(serde_json::json!({"template": "t"})).unwrap(),
            );
        }
        loaded.project_commands = ["trust_", "mcp-", "re_view", "review-pr"]
            .map(String::from)
            .into();
        // `trust` is the TUI's (hidden) screen, passed in as the front end's defs
        let mut builtins = builtin_commands();
        builtins.push(CommandDef {
            name: "trust",
            hidden: true,
            ..CommandDef::DEFAULT
        });
        let mut warnings = Vec::new();
        drop_reserved(&mut loaded, &builtins, &mut warnings);
        let names: Vec<_> = loaded.config.command.keys().cloned().collect();
        assert_eq!(names, ["mine_", "review-pr"]);
        assert!(
            warnings.contains(
                &"project command trust_ looks like the built-in /trust; the project command is ignored"
                    .to_owned()
            ),
            "{warnings:?}"
        );
        assert_eq!(warnings.len(), 3, "{warnings:?}");
    }

    #[test]
    fn project_commands_cannot_take_a_built_in_name_or_alias() {
        let mut loaded = LoadedConfig::default();
        for name in ["Version", "mine", "help"] {
            loaded.config.command.insert(
                name.into(),
                serde_json::from_value(serde_json::json!({"template": "t"})).unwrap(),
            );
        }
        loaded.project_commands = ["Version".into(), "mine".into()].into();
        let mut warnings = Vec::new();
        drop_reserved(&mut loaded, &builtin_commands(), &mut warnings);
        // the user's `help` stays in the config (the registry runs the built-in), the project's
        // `Version` goes
        let names: Vec<_> = loaded.config.command.keys().cloned().collect();
        assert_eq!(names, ["help", "mine"]);
        assert_eq!(
            warnings,
            ["project command Version is built in; the project command is ignored"]
        );
    }
}
