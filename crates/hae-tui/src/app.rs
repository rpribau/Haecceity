//! UI state: folding `AgentEvent`s in, turning keys into `Op`s.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use hae_config::TuiConfig;
use hae_protocol::{
    AgentEvent, McpPrompt, McpStatus, Message, Op, PermissionMode, PermissionReply,
    PermissionRequest, Todo, ToolCall, TrustEntry, TrustKind, TrustStatus, TurnEnd, Usage, Verdict,
};
use ratatui::text::Line;
use ratatui_textarea::{TextArea, WrapMode};

use crate::ask::Act;
use crate::keymap::{Action, Keymap};
use hae_protocol::commands::{self as cmd, Busy, Class, CommandDef, Run};

/// Built-in primary agents (core `builtin_agents`); replace via [`AppState::set_agents`].
const PRIMARY_AGENTS: [&str; 1] = ["build"];
/// Shown when yolo is entered (`docs/design/V0.2.1.md` §B4).
pub(crate) const YOLO_NOTICE: &str = "YOLO: hae approves every tool call, .env reads and writes outside the project included, except project code, hae's config files and repeated failing calls. Shift+Tab leaves it.";
/// Lines a wheel notch scrolls.
const WHEEL: usize = 3;
/// How long an ordinary request that waits must have been on screen, drawn to its end, with no
/// key event, before an approve key acts (T32-001, T33-001; both dialogs are described in
/// `docs/design/notes/T33.md`). Trust items are decided on the trust screen (`crate::trust`).
pub(crate) const APPROVE_WAIT: Duration = Duration::from_millis(750);
pub(crate) const KEY_WINDOW: Duration = Duration::from_secs(1);
/// The model picker is not opened in a transcript area narrower or shorter than this (§C).
const PICKER_MIN_WIDTH: u16 = 20;
const PICKER_MIN_ROWS: u16 = 8;

/// A thinking level as the engine sees it: `(thinking, picker budget)`.
pub(crate) type Level = (bool, Option<u32>);

/// The word for a level (`docs/design/V0.2-UX.md` §C): an unnamed budget is `high`.
pub(crate) fn level_word((thinking, budget): Level) -> &'static str {
    match (thinking, budget) {
        (false, _) => "off",
        (true, Some(1024)) => "low",
        (true, Some(4096)) => "medium",
        (true, Some(16_384)) => "xhigh",
        (true, Some(32_768)) => "max",
        (true, _) => "high",
    }
}

/// One row of the model picker (moved to `hae-protocol`, UI1a; re-exported).
pub use hae_protocol::ModelChoice;

/// `off`, the verified named budgets (`low`, `medium`), `high`; nothing without reasoning.
pub(crate) fn levels(model: &ModelChoice) -> Vec<Level> {
    if !model.reasoning {
        return Vec::new();
    }
    // The level codes of `hae_provider::profile` (UIB1: `xhigh`, `max` above `high`).
    let named = |codes: [u32; 2]| {
        codes
            .into_iter()
            .filter(|b| model.verified_budgets.contains(b))
            .map(|b| (true, Some(b)))
    };
    let mut levels = vec![(false, None)];
    levels.extend(named([1024, 4096]));
    levels.push((true, None));
    levels.extend(named([16_384, 32_768]));
    levels
}

/// `level` when `model` offers it, else `high` (`off` is always offered).
pub(crate) fn shown(model: &ModelChoice, level: Level) -> Level {
    if levels(model).contains(&level) {
        level
    } else {
        (true, None)
    }
}

/// The open model picker: the highlighted row and the level last chosen.
pub(crate) struct Picker {
    pub(crate) selected: usize,
    pub(crate) level: Level,
    /// What was typed to filter the models (TD4).
    pub(crate) filter: String,
}

/// One row of the slash-command popup; `hae` builds the custom ones from the loaded config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandInfo {
    pub name: String,
    pub description: String,
    /// Its template uses `$ARGUMENTS` or `$1`..`$9`: Enter completes instead of running.
    pub takes_args: bool,
    /// Defined by a project layer: marked `project`, and Enter completes instead of running.
    pub project: bool,
    /// AT6: a prompt snippet of the person: Enter puts its text into the editor.
    pub snippet: bool,
}

/// A popup row from the wire's command (UI1a): the host's catalog feeds the TUI too.
impl From<&hae_protocol::catalog::CommandInfo> for CommandInfo {
    fn from(c: &hae_protocol::catalog::CommandInfo) -> Self {
        Self {
            name: c.name.clone(),
            description: c.summary.clone(),
            takes_args: c.takes_args,
            project: c.project,
            snippet: c.snippet,
        }
    }
}

impl CommandInfo {
    fn of(def: &CommandDef) -> Self {
        Self {
            name: def.name.to_owned(),
            description: def.summary.to_owned(),
            takes_args: def.takes_args,
            project: false,
            snippet: false,
        }
    }
}

pub(crate) enum Block {
    User(String),
    /// Under a message sent with `/server:prompt`: whose text it is; ctrl+o opens it.
    FromServer {
        server: String,
        text: String,
    },
    Assistant(String),
    Reasoning(String),
    Tool(Box<ToolRow>),
    Notice {
        text: String,
        error: bool,
    },
    /// The turn's verdict: the outcome line under the answer (TD2, §4.4).
    Verdict(Box<Verdict>),
    /// A `/diff` reply, coloured (`diff.rs`).
    Diff(String),
    /// The compaction rule (TD2, §4.26): turns 1 to this one are a summary now.
    Compacted(usize),
    /// AT6: a command of the screen and its answer, a message's attachments, a steer (`attach.rs`).
    Panel(crate::attach::Panel),
    /// RW7: what a going-back did, or why it did not (`rewind.rs`).
    Rewind(Vec<crate::rewind::Part>),
    /// CB3: a side question (`/btw`) and its answer, no part of the chat.
    Aside(crate::transcript::Aside),
}

#[derive(Clone)]
pub(crate) struct ToolRow {
    pub(crate) call: ToolCall,
    pub(crate) title: Option<String>,
    pub(crate) output: Option<String>,
    pub(crate) is_error: bool,
    /// Unified diff from the `edit` permission metadata or the finished tool's metadata.
    pub(crate) diff: Option<String>,
    /// A `task` call's subagents as their wrapped events told them, one per child session
    /// (SUBAGENTS §8.3); kept after the call ends for the facts of a failed or stopped child.
    pub(crate) subagent: Vec<Child>,
    /// The record the `task` call kept (`metadata.children`, SUBAGENTS §4.4): live from
    /// `ToolCallFinished`, after a resume from the session file. Model text inside: drawn as text.
    pub(crate) children: Vec<serde_json::Value>,
    /// TD2: when it started (the running row's seconds), how long it took, the shell's exit
    /// code, and the person's answer when it asked (`once, by you`).
    pub(crate) started: Option<Instant>,
    pub(crate) secs: Option<f64>,
    pub(crate) exit: Option<i64>,
    pub(crate) allowed: Option<PermissionReply>,
    /// SUBAGENTS SA6: the harness's `task` call of a `/task` or `@agent` the person typed here
    /// (`by you` while it runs; the record says `by: "person"` after).
    pub(crate) person: bool,
    /// AT6: the picture its result carries (`metadata.image`), by reference.
    pub(crate) picture: Option<hae_protocol::Picture>,
}

/// A subagent while it runs (SUBAGENTS §8.3), from the `AgentEvent::Subagent` events of its
/// `task` call: where it is, what it has done, what it has cost.
#[derive(Clone)]
pub(crate) struct Child {
    pub(crate) session: String,
    pub(crate) agent: String,
    /// What the harness said of it when it started: its item of a batch, read-only, its model.
    pub(crate) start: hae_protocol::ChildStart,
    /// How its own turn ended, before its call returns (a batch waits for every child).
    pub(crate) end: Option<hae_protocol::TurnEnd>,
    pub(crate) step: u32,
    /// The call it is on.
    pub(crate) call: Option<ToolCall>,
    pub(crate) calls: u32,
    /// Files its `read` calls opened.
    pub(crate) read: std::collections::BTreeSet<String>,
    /// Prompt and completion tokens of its requests so far.
    pub(crate) tokens: u64,
    /// Its first event: it got its place (a waiting child has sent none).
    pub(crate) since: Instant,
    /// Seconds it ran, once its `task` call ended.
    pub(crate) secs: Option<u64>,
}

/// Rendered lines for one wrap width; `None` after a change.
pub(crate) type Cache = Option<(u16, Vec<Line<'static>>)>;

pub(crate) struct Entry {
    pub(crate) block: Block,
    pub(crate) cache: Cache,
}

/// What the last frame showed of the front request.
pub(crate) struct DialogView {
    pub(crate) id: String,
    /// Body rows on screen when the dialog overflows (0 when it fits or has no room).
    pub(crate) room: usize,
    /// Its end has been drawn at least once (since the terminal last was too small).
    pub(crate) seen: bool,
    /// The first frame of the run of frames that drew it to its end; `None` when the last frame
    /// did not (T35-001).
    pub(crate) since: Option<Instant>,
    /// Approve keys wait [`APPROVE_WAIT`] after `since`.
    pub(crate) wait: bool,
}

/// The model's plan, approved by picking the mode to carry it out in (`exit_plan`).
pub(crate) fn is_plan(request: &PermissionRequest) -> bool {
    request.permission == hae_protocol::keys::EXIT_PLAN
}

/// The model asks the user a question (`ask_user`); answered with an option or typed text, never
/// an approval. Keyed on the permission, not the mode.
pub(crate) fn is_question(request: &PermissionRequest) -> bool {
    request.permission == hae_protocol::keys::ASK_USER
}

/// A question's options as the model sent them: strings only, at most 4.
pub(crate) fn question_options(request: &PermissionRequest) -> Vec<String> {
    let options = request.metadata.get("options").and_then(|o| o.as_array());
    options
        .into_iter()
        .flatten()
        .filter_map(|o| o.as_str().map(str::to_owned))
        .take(4)
        .collect()
}

/// The status-line word for a mode (§B6).
pub(crate) fn mode_word(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Manual => "manual",
        PermissionMode::AcceptEdits => "accept edits",
        PermissionMode::Plan => "plan",
        PermissionMode::Auto => "auto",
        PermissionMode::Yolo => "YOLO",
    }
}

pub(crate) struct Retry {
    pub(crate) attempt: u32,
    pub(crate) until: Instant,
}

/// AT6: a read or a folder's listing asked for what the person attached: the engine names no call.
pub(crate) fn is_attach(request: &PermissionRequest) -> bool {
    let p = request.permission.as_str();
    (p == hae_protocol::keys::READ || p == hae_protocol::keys::EXTERNAL_DIRECTORY)
        && request.child.is_none()
        && request.tool_call_id.as_deref() == Some("")
}

/// The agent's snippet (AT6): saved or not, never always.
pub(crate) fn is_snippet(request: &PermissionRequest) -> bool {
    request.permission == hae_protocol::keys::SNIPPET
}

/// A server's prompt (0.3.2, V0.3.2-PART-B.md §5.2): sent this time or not, never always.
pub(crate) fn is_server_prompt(request: &PermissionRequest) -> bool {
    request.permission == hae_protocol::keys::SERVER_PROMPT
}

/// Everything on screen: transcript (user, assistant markdown, collapsible reasoning, tool
/// rows), prompt editor, pending permission dialog, status line (agent, model, thinking,
/// tokens / context %), retry banner, todo list, MCP status.
pub struct AppState {
    pub(crate) keymap: Keymap,
    pub(crate) entries: Vec<Entry>,
    pub(crate) input: TextArea<'static>,
    /// FIFO; each closes on its `PermissionResolved`.
    pub(crate) pending: VecDeque<PermissionRequest>,
    /// Requests already answered locally, hidden until the engine resolves them.
    pub(crate) replied: HashSet<String>,
    /// Every trust item of the session (`AgentEvent::TrustState`): the trust screen's rows, the
    /// notice line and the `trust N` status segment.
    pub(crate) trust: Vec<TrustEntry>,
    /// The open trust screen (`/trust`, `/mcp`), drawn over the transcript.
    pub(crate) trust_screen: Option<crate::trust::TrustScreen>,
    /// Reject-with-feedback text being typed for the front request.
    pub(crate) feedback: Option<String>,
    /// TD3: who holds the keys while an ask waits, and its selected choice.
    pub(crate) ask_focus: Option<crate::ask::AskFocus>,
    pub(crate) agent: String,
    /// The permission mode last asked of the engine (it sends no ack, §B4).
    pub(crate) mode: PermissionMode,
    /// Started with `hae --yolo`: yolo is in the Shift+Tab cycle and the plan dialog.
    pub(crate) yolo: bool,
    pub(crate) model: String,
    pub(crate) thinking: bool,
    /// The engine's reported picker budget; with `thinking` it gives the status-line level.
    pub(crate) reasoning_budget: Option<u32>,
    pub(crate) usage: Option<(Usage, u64)>,
    pub(crate) retry: Option<Retry>,
    /// A rate limit lowered the subagents at once to one, for the rest of this chat (W18).
    pub(crate) one_at_a_time: bool,
    pub(crate) todos: Vec<Todo>,
    pub(crate) mcp: BTreeMap<String, McpStatus>,
    /// What each server offers as `/server:prompt` (`McpOffers`): rows while it is connected.
    pub(crate) offers: BTreeMap<String, Vec<McpPrompt>>,
    pub(crate) busy: bool,
    /// Prompts sent to the engine whose turn has not started, in send order. The flag marks a
    /// prompt already in the transcript (sent while idle); the rest wait for their turn.
    pub(crate) queued: VecDeque<(String, bool)>,
    /// AT6: what goes with the next message, the completion, the steers on their way.
    pub(crate) attach: crate::attach::Attach,
    /// CB2: `/copy` goes through `pbcopy`: this is Terminal.app, which ignores OSC 52.
    pub(crate) pbcopy: bool,
    /// CB2: an escape sequence for the terminal itself, written before the next frame.
    pub(crate) to_terminal: Option<String>,
    pub(crate) show_thinking: bool,
    agents: Vec<String>,
    /// SUBAGENTS SA6 (Q-C): `(name, read-only)` of the subagents `@name` may start, and the
    /// folder where an `@name` file wins over the agent (`set_subagents`).
    pub(crate) subagents: Vec<(String, bool)>,
    pub(crate) subagent_dir: Option<std::path::PathBuf>,
    /// The person sent `/task` or `@agent` while idle: the turn's first `task` call is theirs.
    person_task: bool,
    pub(crate) models: Vec<ModelChoice>,
    models_of: Option<Box<dyn Fn() -> Vec<ModelChoice> + Send>>,
    /// Agents that pin a model in their config: name → model id.
    pub(crate) pinned: BTreeMap<String, String>,
    /// The open model picker.
    pub(crate) picker: Option<Picker>,
    /// The open `/resume` picker (`resume.rs`).
    pub(crate) resume: Option<crate::resume::ResumePicker>,
    /// The open keys place (`?`, `/help`; `places.rs`).
    pub(crate) help: Option<crate::places::Help>,
    /// The open web log place (`/web log`; `places.rs`).
    pub(crate) web_log: Option<crate::places::WebLog>,
    /// RW7: going back in the chat: its open picker, the two Escs (`rewind.rs`).
    pub(crate) rewind: crate::rewind::Rewind,
    /// The open map (`/knowledge`, TD5; `map.rs`): the whole screen while open.
    pub(crate) map: Option<crate::map::MapPlace>,
    /// TT1: the map closed before its own `/team` was answered: that answer opens no place.
    pub(crate) map_left_team: bool,
    /// The last completed turn's verdict, until the next turn starts.
    pub(crate) verdict: Option<Verdict>,
    /// TK6: the team's last `TeamUpdated` as the notices said it (pending publish, new directives).
    team_said: (bool, u64),
    /// The `knowledge.max_nodes` notice was shown (once per session).
    capped_said: bool,
    /// TKL: the open card question (§6.3), answered by one key on an empty editor.
    pub(crate) card_ask: Option<CardAsk>,
    /// TD6: the card this session was linked to from the card question (the status line's `#42`).
    pub(crate) linked_card: Option<String>,
    /// SB1 `[SA15]`: the isolation of the agent's commands in words while it is not fully on
    /// (`isolation off`), shown in the status line for the whole session.
    pub(crate) isolation_off: Option<&'static str>,
    /// TD6: the open `/team` or `/kanban` place (`team.rs`).
    pub(crate) team_place: Option<crate::team::TeamPlace>,
    /// TD7: `TeamUpdated` came while the place was open; the tick asks for its view again.
    pub(crate) team_stale: bool,
    /// TD7: the key the map opens at once the bare `/knowledge` reply arrives (`/team`'s Enter).
    pub(crate) map_then: Option<String>,
    /// The evidence panel is toggled on (drawn when no dialog or picker is over it).
    pub(crate) evidence_open: bool,
    /// The last frame's transcript area (width, rows), before a dialog or popup took part of it.
    pub(crate) transcript_size: Option<(u16, u16)>,
    /// The slash-command popup's rows in display order (see [`Self::set_commands`]).
    pub(crate) commands: Vec<CommandInfo>,
    /// The custom commands as given to [`Self::set_commands`].
    custom: Vec<CommandInfo>,
    commands_of: Option<Box<dyn Fn() -> Vec<CommandInfo> + Send>>,
    /// Core's built-in commands (`set_builtins`); the TUI's own are in `crate::commands`.
    core_commands: Vec<CommandDef>,
    /// The popup's selected row among the matching ones.
    pub(crate) slash_selected: usize,
    /// Esc closed the popup for exactly this editor text.
    pub(crate) dismissed: Option<String>,
    /// Set by `render`: the last frame drew the popup, so Tab and Enter act on it.
    pub(crate) slash_drawn: bool,
    /// Lines scrolled up from the bottom (0 = follow the stream).
    pub(crate) scroll: usize,
    /// PageUp/PageDown step: the last transcript view's rows − 2 (10 before the first frame).
    pub(crate) page: usize,
    /// Width and line count of the last transcript frame, to hold a scrolled view in place.
    pub(crate) last_view: Option<(u16, usize)>,
    /// Lines arrived while scrolled up (the indicator says `new output`).
    pub(crate) new_output: bool,
    /// `tui.mouse`: the wheel is captured and the welcome screen says so.
    pub(crate) mouse: bool,
    /// First body line shown by a dialog taller than its room (T30-003).
    pub(crate) dialog_scroll: usize,
    /// Set by `render` for the front request; approve keys need its end shown long enough.
    pub(crate) dialog_view: Option<DialogView>,
    /// When the last key event of any kind arrived (T33-001).
    last_key: Option<Instant>,
    /// The time source of the approve-key wait; tests replace it.
    pub(crate) clock: Box<dyn Fn() -> Instant + Send>,
    pub(crate) dirty: bool,
    /// When the running turn started: the status line's seconds (§3.5).
    pub(crate) busy_since: Option<Instant>,
    /// The seconds the last frame showed, so the tick redraws only when they change.
    pub(crate) shown_secs: Option<u64>,
    /// The project the empty screen and the terminal's title name (TD1, §4.2).
    pub(crate) project: Option<Project>,
    /// FR3: on this machine's first session, one example question under the empty screen.
    pub(crate) example: Option<String>,
    /// What the knowledge build is reading (V0.3.1 §5.3), asked on each tick.
    reading_of: Option<Box<dyn Fn() -> hae_protocol::wire::Reading + Send>>,
    /// The reading the status line shows (the last tick's).
    pub(crate) reading: Option<hae_protocol::wire::Reading>,
    /// The config's `tui` section: the look is detected from it at start (TD0).
    pub(crate) config: TuiConfig,
    /// The transcript's turn focus and folds (TD2, `transcript.rs`).
    pub(crate) td: crate::transcript::View,
    /// Last `AgentEvent::Error`; reported if the engine stops before the user quits.
    pub(crate) last_error: Option<String>,
    quit: bool,
}

impl AppState {
    pub fn new(config: TuiConfig) -> Self {
        let mut state = Self {
            keymap: Keymap::new(&config.keybinds),
            entries: Vec::new(),
            input: new_input(),
            pending: VecDeque::new(),
            replied: HashSet::new(),
            trust: Vec::new(),
            trust_screen: None,
            feedback: None,
            ask_focus: None,
            agent: PRIMARY_AGENTS[0].to_owned(),
            mode: PermissionMode::Manual,
            yolo: false,
            model: String::new(),
            thinking: true,
            reasoning_budget: None,
            usage: None,
            retry: None,
            one_at_a_time: false,
            todos: Vec::new(),
            mcp: BTreeMap::new(),
            offers: BTreeMap::new(),
            busy: false,
            queued: VecDeque::new(),
            attach: Default::default(),
            pbcopy: false,
            to_terminal: None,
            show_thinking: config.show_thinking,
            agents: PRIMARY_AGENTS.map(str::to_owned).to_vec(),
            subagents: Vec::new(),
            subagent_dir: None,
            person_task: false,
            models: Vec::new(),
            models_of: None,
            pinned: BTreeMap::new(),
            picker: None,
            resume: None,
            help: None,
            web_log: None,
            rewind: Default::default(),
            map: None,
            map_left_team: false,
            verdict: None,
            team_said: (false, 0),
            capped_said: false,
            card_ask: None,
            linked_card: None,
            isolation_off: isolation_words(hae_config::child::isolation()),
            team_place: None,
            team_stale: false,
            map_then: None,
            evidence_open: false,
            transcript_size: None,
            commands: Vec::new(),
            custom: Vec::new(),
            commands_of: None,
            core_commands: Vec::new(),
            slash_selected: 0,
            dismissed: None,
            slash_drawn: false,
            scroll: 0,
            page: 10,
            last_view: None,
            new_output: false,
            mouse: config.mouse,
            dialog_scroll: 0,
            dialog_view: None,
            last_key: None,
            clock: Box::new(Instant::now),
            dirty: true,
            busy_since: None,
            shown_secs: None,
            project: None,
            example: None,
            reading_of: None,
            reading: None,
            config: config.clone(),
            td: crate::transcript::View::default(),
            last_error: None,
            quit: false,
        };
        state.set_commands(Vec::new());
        state
    }

    /// Fold one engine event into the state. Deltas are coalesced; rendering happens on tick.
    pub fn apply(&mut self, event: &AgentEvent) {
        self.dirty = true;
        if crate::attach::saved_snippet(event) {
            self.reread_commands();
        }
        match event {
            AgentEvent::SessionStarted {
                agent,
                model,
                thinking,
                reasoning_budget,
                ..
            }
            | AgentEvent::SettingsChanged {
                agent,
                model,
                thinking,
                reasoning_budget,
            } => {
                self.agent.clone_from(agent);
                self.model.clone_from(model);
                self.thinking = *thinking;
                self.reasoning_budget = *reasoning_budget;
            }
            AgentEvent::TurnStarted => {
                self.busy = true;
                self.busy_since = Some((self.clock)());
                self.verdict = None;
                // The person moved on without answering: the typed command stays (the fallback).
                if let Some(ask) = self.card_ask.take() {
                    self.notice(&ask.fallback(), false);
                }
                self.turn_began();
                self.rewind_turn_began();
                // the engine starts one turn per accepted prompt, in send order; a steer the last
                // turn did not take goes before them
                if !self.steer_became_next()
                    && let Some((text, shown)) = self.queued.pop_front()
                    && !shown
                {
                    self.push(Block::User(text));
                }
            }
            AgentEvent::StepStarted { .. } => self.retry = None,
            AgentEvent::ReasoningDelta { text } => self.delta(text, true),
            AgentEvent::TextDelta { text } => self.delta(text, false),
            AgentEvent::ToolCallStarted { call } => {
                let started = Some((self.clock)());
                // the engine names its own call `call_person_…`; only a `/task` typed here counts
                let person = call.name == "task"
                    && call.id.starts_with("call_person_")
                    && std::mem::take(&mut self.person_task);
                self.push(Block::Tool(Box::new(ToolRow {
                    started,
                    person,
                    ..ToolRow::new(call.clone())
                })))
            }
            AgentEvent::ToolCallFinished {
                call_id,
                title,
                output,
                is_error,
                metadata,
            } => {
                let now = (self.clock)();
                if let Some((row, cache)) = self.tool_row(call_id) {
                    row.title = Some(title.clone());
                    row.output = Some(output.clone());
                    row.is_error = *is_error;
                    row.exit = metadata.get("exit").and_then(|e| e.as_i64());
                    row.secs =
                        (row.started).map(|t| now.saturating_duration_since(t).as_secs_f64());
                    for child in &mut row.subagent {
                        let secs = now.saturating_duration_since(child.since).as_secs();
                        child.secs.get_or_insert(secs);
                    }
                    row.children = children_of(metadata);
                    row.picture = crate::attach::picture_of(metadata);
                    // allowed edits never ask, so the diff may only arrive here
                    if let Some(diff) = metadata.get("diff").and_then(|d| d.as_str()) {
                        row.diff = Some(diff.to_owned());
                    }
                    *cache = None;
                }
            }
            AgentEvent::PermissionRequested { request } => {
                let diff = request.metadata.get("diff").and_then(|d| d.as_str());
                // a child's call is no row here, though its id can be one's (T82-006)
                if request.child.is_none()
                    && let (Some(id), Some(diff)) = (&request.tool_call_id, diff)
                    && let Some((row, cache)) = self.tool_row(id)
                {
                    row.diff = Some(diff.to_owned());
                    *cache = None;
                }
                self.pending.push_back(request.clone());
            }
            AgentEvent::TrustState { items } => self.trust.clone_from(items),
            // The screen reads `TrustState`; these are for `hae run` and other clients.
            AgentEvent::TrustPending { .. } | AgentEvent::TrustResolved { .. } => {}
            AgentEvent::PermissionResolved { request_id, reply } => {
                if self.front_request().is_some_and(|r| r.id == *request_id) {
                    self.feedback = None;
                }
                let now = (self.clock)();
                let call = (self.pending.iter())
                    .find(|r| r.id == *request_id && r.child.is_none())
                    .and_then(|r| r.tool_call_id.clone());
                if let Some(call) = call
                    && let Some((row, cache)) = self.tool_row(&call)
                {
                    row.allowed = Some(reply.clone());
                    // the command starts now: the person's thinking is not its time (T99-011)
                    row.started = Some(now);
                    *cache = None;
                }
                let prompt = (self.pending.iter())
                    .find(|r| r.id == *request_id && is_server_prompt(r))
                    .cloned();
                if let Some(request) = prompt {
                    self.server_prompt_answered(&request, reply);
                }
                self.pending.retain(|r| r.id != *request_id);
                self.replied.remove(request_id);
            }
            AgentEvent::Retrying {
                attempt, delay_ms, ..
            } => {
                self.retry = Some(Retry {
                    attempt: *attempt,
                    until: Instant::now() + std::time::Duration::from_millis(*delay_ms),
                });
            }
            AgentEvent::UsageUpdated {
                usage,
                context_window,
            } => self.usage = Some((*usage, *context_window)),
            AgentEvent::TodosUpdated { todos } => self.todos.clone_from(todos),
            AgentEvent::CompactionStarted { auto } => self.notice(
                &format!(
                    "{}{}",
                    if *auto {
                        "Context is full, compacting the session"
                    } else {
                        "Compacting the session"
                    },
                    crate::theme::glyph(crate::theme::ELLIPSIS)
                ),
                false,
            ),
            AgentEvent::CompactionFinished => {
                self.drop_compacting();
                let turns = (self.entries.iter())
                    .filter(|e| matches!(e.block, Block::User(_)))
                    .count();
                self.push(Block::Compacted(turns));
            }
            AgentEvent::McpStatusChanged { server, status } => {
                self.mcp.insert(server.clone(), status.clone());
                self.rebuild_commands();
            }
            // SA7a W18: a state of the chat, not a failure: the status line says it
            AgentEvent::Error { message }
                if message == hae_protocol::text::SUBAGENTS_ONE_AT_A_TIME =>
            {
                self.one_at_a_time = true;
            }
            // RW7: what the engine says of a going-back, in the words of the mock
            AgentEvent::Error { message } if self.rewind_error(message) => {}
            AgentEvent::Error { message } => {
                // nothing started: the line is no turn
                if message.starts_with("unknown command /")
                    && let Some(e) = self.entries.last_mut()
                    && let Block::User(line) = &e.block
                {
                    e.block = Block::Panel(crate::attach::Panel::Said(line.clone()));
                    e.cache = None;
                }
                if message == crate::attach::STEER_REFUSED {
                    self.steer_refused();
                }
                self.last_error = Some(message.clone());
                self.notice(message, true);
            }
            AgentEvent::Subagent {
                parent_call_id,
                session_id,
                agent,
                start,
                event,
            } => {
                let now = (self.clock)();
                if let Some((row, cache)) = self.tool_row(parent_call_id)
                    && row.output.is_none()
                {
                    let at = match (row.subagent.iter()).position(|c| c.session == *session_id) {
                        Some(at) => at,
                        None => {
                            row.subagent.push(Child {
                                session: session_id.clone(),
                                agent: agent.clone(),
                                start: start.clone().unwrap_or_default(),
                                end: None,
                                step: 0,
                                call: None,
                                calls: 0,
                                read: Default::default(),
                                tokens: 0,
                                since: now,
                                secs: None,
                            });
                            row.subagent.len() - 1
                        }
                    };
                    let child = &mut row.subagent[at];
                    match event.as_ref() {
                        AgentEvent::StepStarted { step } => child.step = *step,
                        AgentEvent::ToolCallStarted { call } => {
                            child.calls += 1;
                            if call.name == hae_protocol::keys::READ
                                && let Ok(args) =
                                    serde_json::from_str::<serde_json::Value>(&call.arguments)
                                && let Some(path) = args.get("filePath").and_then(|p| p.as_str())
                            {
                                child.read.insert(path.to_owned());
                            }
                            child.call = Some(call.clone());
                        }
                        // one per step, the step's own request (`run.rs`, `last_usage`)
                        AgentEvent::UsageUpdated { usage, .. } => {
                            child.tokens += usage.prompt_tokens + usage.completion_tokens;
                        }
                        AgentEvent::TurnFinished { reason } => {
                            child.end = Some(reason.clone());
                            let secs = now.saturating_duration_since(child.since).as_secs();
                            child.secs = Some(secs);
                        }
                        _ => {}
                    }
                    *cache = None;
                }
            }
            AgentEvent::TurnVerdict { verdict } => {
                self.push(Block::Verdict(Box::new(verdict.clone())));
                self.verdict = Some(verdict.clone());
            }
            // `data.diff` marks a diff to colour (CM5 `/diff`); other replies are notices.
            AgentEvent::CommandReply {
                name,
                text,
                is_error: false,
                data,
                ..
            } if name == "diff" && data.get("diff").is_some() => {
                self.push(Block::Diff(text.clone()));
            }
            AgentEvent::CommandReply {
                name,
                text,
                is_error,
                data,
                ..
            } => {
                // MP2: `/mcp resources` is asked for the `@server:` list; a typed one is a notice.
                if name == "mcp" && self.resources_reply(data, *is_error) {
                    return;
                }
                if matches!(name.as_str(), "attach" | "snippet") {
                    return self.attach_reply(name, text, *is_error, data);
                }
                if matches!(name.as_str(), "rewind" | "undo" | "redo" | "retry") {
                    return self.rewind_reply(name, text, *is_error, data);
                }
                if name == "branch" && self.branch_reply(data) {
                    return;
                }
                if name == "btw" {
                    return self.aside_reply(text, *is_error, data);
                }
                // TD5: the map's own replies (CH6: also of `/note`), and the bare `/knowledge`
                // opening it
                if let Some(map) = self.map.as_mut().filter(|m| m.waits_for(name)) {
                    map.reply(name, text, *is_error, data);
                    return;
                }
                if name == "team" && std::mem::take(&mut self.map_left_team) {
                    return;
                }
                if name == "knowledge" {
                    let then = self.map_then.take();
                    let project = self.project.as_ref().map_or("this project", |p| &p.name);
                    if !is_error
                        && let Some(mut map) = crate::map::MapPlace::from_overview(data, project)
                    {
                        if let Some(key) = then {
                            map.open_at(key);
                        }
                        self.map = Some(map);
                        return;
                    }
                }
                // `/resume` alone: its sessions as a picker instead of text (CM6)
                if !is_error
                    && name == "resume"
                    && let Some(picker) = crate::resume::ResumePicker::from_data(data)
                {
                    self.resume = Some(picker);
                    return;
                }
                // `/web log`: its requests as a place (TD4 §4.23)
                if !is_error
                    && name == "web"
                    && let Some(log) = crate::places::WebLog::from_data(data)
                {
                    self.web_log = Some(log);
                    return;
                }
                // TD6: `/team` and `/kanban` as places when their reply carries the view; the
                // forge's people are a notice unless the start place asked for them (T99-002)
                let start = self.team_place.as_ref().is_some_and(|p| p.is_start());
                if !is_error
                    && (start || data.get("collaborators").is_none())
                    && let Some(mut place) =
                        crate::team::TeamPlace::from_reply(name, data, crate::team::unix_now())
                {
                    // TD7: a refreshed view keeps the selection and the opened lanes
                    if let Some(old) = self.team_place.take().filter(|o| o.command() == name) {
                        place.keep(old);
                    }
                    self.team_place = Some(place);
                    return;
                }
                self.notice(text, *is_error);
            }
            // another session in the same engine (CM6): its transcript replaces this one
            AgentEvent::SessionLoaded {
                session_id,
                title,
                messages,
                went_back,
                ..
            } => {
                // RW7: the same chat, shorter or whole again: the line after says it, not this
                let mut said = None;
                if let Some(went) = went_back {
                    let Some(kept) = self.rewind_loaded(went) else {
                        return;
                    };
                    said = Some(kept);
                }
                let branch = match said {
                    None => self.rewind_reset(session_id),
                    Some(_) => None,
                };
                self.entries.clear();
                self.todos.clear();
                self.one_at_a_time = false;
                self.usage = None;
                self.verdict = None;
                self.linked_card = None;
                self.team_place = None;
                self.retry = None;
                self.evidence_open = false;
                self.resume = None;
                self.picker = None;
                self.help = None;
                self.web_log = None;
                self.scroll = 0;
                self.new_output = false;
                self.last_view = None;
                self.td = crate::transcript::View::default();
                self.restore(messages);
                if let Some(kept) = said {
                    self.entries.extend(kept);
                    return;
                }
                if let Some(parts) = branch {
                    self.push(Block::Rewind(parts));
                    return;
                }
                let name = title.as_deref().unwrap_or(session_id);
                let text = if messages.is_empty() {
                    format!("New session {session_id}.")
                } else {
                    format!("Resumed session {name}.")
                };
                self.notice(&text, false);
            }
            AgentEvent::Reminder { .. } | AgentEvent::HookFinished { .. } => {}
            // 0.3.2: the terminal keeps its own queue.
            AgentEvent::QueueChanged { .. } => {}
            AgentEvent::McpOffers {
                server, prompts, ..
            } => {
                self.offers.insert(server.clone(), prompts.clone());
                self.rebuild_commands();
            }
            // The knowledge core's counts (KC0b): `/knowledge status` shows them; nothing to draw.
            // TD7: an open map reads its page again once a build or batch is done.
            AgentEvent::KnowledgeUpdated {
                building, capped, ..
            } => {
                if *capped && !self.capped_said {
                    self.capped_said = true;
                    self.notice(
                        "the map is full: later nodes of a build are not stored (web page, \
                         Settings › Knowledge and chats: Most things on the map, or Folders \
                         left out)",
                        false,
                    );
                }
                if let Some(map) = self.map.as_mut().filter(|_| !building) {
                    map.stale = true;
                }
            }
            // RETR: one quiet line when the engine attached map hits to the message.
            AgentEvent::KnowledgeAttached { hits, .. } => {
                let s = if *hits == 1 { "" } else { "s" };
                self.notice(&format!("knowledge map: {hits} hit{s} attached"), false);
            }
            AgentEvent::Attached { attachments } => self.sent(attachments),
            AgentEvent::Steered { text, .. } => self.steered(text),
            // TK6: the team layer as notice lines (the web UI has its place).
            AgentEvent::TeamUpdated {
                syncing,
                pending_publish,
                new_directives,
                ..
            } => {
                let (was_pending, was_new) = self.team_said;
                if *pending_publish && !was_pending {
                    self.notice(
                        "A work record waits for you: /team publish --view shows it exactly as it would leave, /team publish sends it.",
                        false,
                    );
                }
                if *new_directives > was_new {
                    self.notice(
                        &format!("{new_directives} new team directive(s): /team lists them."),
                        false,
                    );
                }
                self.team_said = (*pending_publish, *new_directives);
                // TD7: an open `/team` or `/kanban` asks for its view again
                self.team_stale |= self.team_place.is_some() && !syncing;
            }
            AgentEvent::CardProposed {
                request_id,
                card,
                title,
                reasons,
                ..
            } => {
                self.card_ask = Some(CardAsk {
                    request_id: request_id.clone(),
                    card: card.clone(),
                    title: title.clone(),
                    reason: reasons.first().cloned(),
                });
            }
            // Every engine mode change (`/mode`, `/plan`, a plan approval, `SetMode`), UI9.
            AgentEvent::ModeChanged { mode } => self.change_mode(*mode),
            AgentEvent::TurnFinished { reason } => {
                self.rewind_turn_ended();
                self.busy = false;
                self.busy_since = None;
                self.retry = None;
                // the turn is over, so nothing can still be waiting for an answer
                self.pending.clear();
                self.replied.clear();
                self.feedback = None;
                match reason {
                    TurnEnd::Completed => {}
                    TurnEnd::Interrupted => self.notice("Interrupted.", false),
                    TurnEnd::PermissionRejected => self.notice("Permission rejected.", false),
                    TurnEnd::MaxSteps => self.notice("Step limit reached.", false),
                    TurnEnd::Failed { message } => self.notice(&format!("Error: {message}"), true),
                }
            }
        }
    }

    /// The rule says it once: the "compacting" note it replaces goes (TD2, §4.26); a steer cuts it.
    pub(crate) fn drop_compacting(&mut self) {
        if (self.entries.last()).is_some_and(|e| {
            matches!(&e.block, Block::Notice { text, .. } if text.contains("ompacting the session"))
        }) {
            self.entries.pop();
        }
    }

    /// The mode the engine was started in (default `manual`); yolo adds its notice.
    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.dirty = true;
        self.change_mode(mode);
    }

    /// Whether the agent's name is drawn: not when it is the only primary agent (`build` alone),
    /// where it says nothing and Tab does nothing.
    pub(crate) fn agent_shown(&self) -> bool {
        self.agents.len() > 1 || !self.agents.contains(&self.agent)
    }

    /// `hae --yolo`: puts yolo in the Shift+Tab cycle and the plan dialog.
    pub fn allow_yolo(&mut self, allowed: bool) {
        self.yolo = allowed;
    }

    fn change_mode(&mut self, mode: PermissionMode) {
        if mode == PermissionMode::Yolo && self.mode != mode {
            self.notice(YOLO_NOTICE, true);
        }
        self.mode = mode;
    }

    /// Shift+Tab: `manual → accept edits → auto → (yolo →) plan → manual` (§B4).
    fn cycle_mode(&mut self) -> Op {
        use PermissionMode::*;
        let order: &[PermissionMode] = if self.yolo {
            &[Manual, AcceptEdits, Auto, Yolo, Plan]
        } else {
            &[Manual, AcceptEdits, Auto, Plan]
        };
        let next = order
            .iter()
            .position(|m| *m == self.mode)
            .map_or(Manual, |i| order[(i + 1) % order.len()]);
        self.change_mode(next);
        Op::SetMode {
            mode: next,
            approve: None,
        }
    }

    /// Replace the primary agents that Tab cycles through (default `build`).
    /// The project the empty screen names, what stands there and what hae knows of it (§4.2).
    pub fn set_project(&mut self, project: Project) {
        self.project = Some(project);
        self.dirty = true;
    }

    /// FR3 (V0.3.1 §5.5): the very first session of this machine shows one quiet example of a
    /// question about the project on its empty screen.
    pub fn set_example(&mut self, example: String) {
        self.example = Some(example);
        self.dirty = true;
    }

    /// The terminal's title (OSC 2, §2): the project first.
    pub fn title(&self) -> String {
        match &self.project {
            Some(p) => format!(
                "{} {} hae",
                hae_protocol::visible(&p.name),
                crate::theme::glyph(crate::theme::SEP)
            ),
            None => "hae".to_owned(),
        }
    }

    /// Called on every tick: a redraw when the running turn's seconds change (every second, or
    /// every 5 s with reduced motion, §3.5); nothing moves otherwise.
    pub fn tick(&mut self) {
        self.rewind_tick();
        let secs = self.busy_secs();
        if secs != self.shown_secs {
            self.dirty = true;
        }
        let reading = self.reading_of.as_ref().map(|f| f());
        if reading != self.reading {
            self.reading = reading;
            self.dirty = true;
        }
    }

    /// Where the status line reads what the knowledge build is reading (V0.3.1 §5.3): asked on
    /// every tick; the segment shows while the phase is neither `done` nor `off`.
    pub fn set_reading(&mut self, reading: Box<dyn Fn() -> hae_protocol::wire::Reading + Send>) {
        self.reading = Some(reading());
        self.reading_of = Some(reading);
        self.dirty = true;
    }

    /// The seconds the status line shows for the running turn, in steps of the motion setting.
    /// None for a screen reader: nothing changes by itself.
    pub(crate) fn busy_secs(&self) -> Option<u64> {
        let since = self.busy_since.filter(|_| !crate::theme::reader())?;
        let secs = (self.clock)().saturating_duration_since(since).as_secs();
        let step = match crate::theme::look().motion {
            crate::theme::Motion::Full => 1,
            crate::theme::Motion::Reduced => 5,
        };
        Some(secs - secs % step)
    }

    /// SUBAGENTS SA6 (Q-C): the subagents `@name` may start (`hae_core::person_subagents`), and
    /// the working directory, where a file of the same name keeps `@name` a file reference.
    pub fn set_subagents(&mut self, subagents: Vec<(String, bool)>, dir: std::path::PathBuf) {
        self.subagents = subagents;
        self.subagent_dir = Some(dir);
    }

    /// The composer's text starts with `@<subagent>`: `Some((name, read-only, a file of that
    /// name is here))`. The words of the gap row (SA7a `at-agent`, `at-file`).
    pub(crate) fn at_subagent(&self, text: &str) -> Option<(&str, bool, bool)> {
        let rest = text.trim_start().strip_prefix('@')?;
        let name = rest.split(char::is_whitespace).next()?;
        let (name, read_only) = self.subagents.iter().find(|(n, _)| n == name)?;
        let file = (self.subagent_dir.as_ref()).is_some_and(|d| d.join(name).exists());
        Some((name, *read_only, file))
    }

    pub fn set_agents(&mut self, agents: Vec<String>) {
        if !agents.is_empty() {
            self.agents = agents;
        }
    }

    /// The models the picker lists (the provider's table, then configured models outside it).
    pub fn set_models(&mut self, models: Vec<ModelChoice>) {
        self.models = models;
    }

    /// [`Self::set_models`] from a source read again each time the picker opens (T93-001: a
    /// provider's live list can arrive after the start).
    pub fn set_model_source(&mut self, models: Box<dyn Fn() -> Vec<ModelChoice> + Send>) {
        self.models = models();
        self.models_of = Some(models);
    }

    /// The agents that pin a model: the picker says the pin wins (`docs/design/V0.2-UX.md` §C).
    pub fn set_pinned_models(&mut self, pinned: BTreeMap<String, String>) {
        self.pinned = pinned;
    }

    /// The picker's rows: the models set, then the model in use when it is not among them.
    pub(crate) fn picker_rows(&self) -> Vec<ModelChoice> {
        let mut rows = self.models.clone();
        if !self.model.is_empty() && !rows.iter().any(|m| m.answers_to(&self.model)) {
            rows.push(ModelChoice {
                id: self.model.clone(),
                // not shown by the picker; the engine resolves the reference
                provider: String::new(),
                context_window: 0,
                reasoning: true,
                verified_budgets: Vec::new(),
                note: Some("not in hae's table".to_owned()),
                ..ModelChoice::default()
            });
        }
        rows
    }

    /// `/model` or `/models` alone: the picker on the model in use and the current level, or
    /// the plain notice when the last frame's transcript area is too small for it.
    pub(crate) fn open_picker(&mut self) {
        if let Some(models) = &self.models_of {
            self.models = models();
        }
        if self
            .transcript_size
            .is_some_and(|(w, h)| w < PICKER_MIN_WIDTH || h < PICKER_MIN_ROWS)
        {
            self.show_choices("model");
            return;
        }
        let selected = self
            .picker_rows()
            .iter()
            .position(|m| m.answers_to(&self.model))
            .unwrap_or(0);
        self.picker = Some(Picker {
            selected,
            level: (
                self.thinking,
                self.reasoning_budget.filter(|_| self.thinking),
            ),
            filter: String::new(),
        });
    }

    /// Close the picker when the transcript area shrank below its minimum (called by `render`).
    pub(crate) fn picker_fits(&mut self, width: u16, rows: u16) {
        self.transcript_size = Some((width, rows));
        if self.picker.is_some() && (width < PICKER_MIN_WIDTH || rows < PICKER_MIN_ROWS) {
            self.picker = None;
            self.show_choices("model");
        }
    }

    /// A key for the open picker; `None` when it is closed. Esc and Ctrl+C close it (Ctrl+C
    /// must not quit here, F13), Ctrl+D quits, anything else does nothing.
    fn picker_key(&mut self, key: &KeyEvent, action: Option<Action>) -> Option<Option<Op>> {
        self.picker.as_ref()?;
        if action == Some(Action::Exit) {
            return Some(self.shutdown());
        }
        if action == Some(Action::InputClear) {
            self.picker = None;
            return Some(None);
        }
        if key.code == KeyCode::Esc {
            self.picker = None;
            return Some(None);
        }
        // TD4: typing filters the models
        let picker = self.picker.as_mut()?;
        if crate::places::edit_filter(&mut picker.filter, key) {
            picker.selected = 0;
            return Some(None);
        }
        let rows = self.picker_shown();
        let count = rows.len();
        if count == 0 || !key.modifiers.is_empty() {
            return Some(None);
        }
        let picker = self.picker.as_mut()?;
        let selected = picker.selected.min(count - 1);
        let row = &rows[selected];
        let shown = shown(row, picker.level);
        match key.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Up => picker.selected = (selected + count - 1) % count,
            KeyCode::Down => picker.selected = (selected + 1) % count,
            KeyCode::Left | KeyCode::Right => {
                let levels = levels(row);
                if let Some(i) = levels.iter().position(|l| *l == shown) {
                    let j = if key.code == KeyCode::Left {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(levels.len() - 1)
                    };
                    picker.level = levels[j];
                }
            }
            KeyCode::Enter => {
                // a model without thinking takes the model only and keeps the session's level
                let op = Op::SetModel {
                    model: row.id.clone(),
                    thinking: row.reasoning.then_some(shown.0),
                    reasoning_budget: shown.1.filter(|_| row.reasoning),
                };
                self.picker = None;
                return Some(Some(op));
            }
            _ => {}
        }
        Some(None)
    }

    /// The custom slash commands the popup lists after the built-ins: a row named like a
    /// built-in (or its alias) is dropped (the built-in runs), except a user row for a
    /// `Class::Prompt` built-in, which replaces it; so is a name with whitespace (it can never be
    /// typed as one word).
    pub fn set_commands(&mut self, commands: Vec<CommandInfo>) {
        self.custom = commands;
        self.rebuild_commands();
    }

    /// [`Self::set_commands`] from a source read again once a snippet was saved or deleted (AT6).
    pub fn set_command_source(&mut self, commands: Box<dyn Fn() -> Vec<CommandInfo> + Send>) {
        self.commands_of = Some(commands);
        self.reread_commands();
    }

    pub(crate) fn reread_commands(&mut self) {
        if let Some(commands) = &self.commands_of {
            self.set_commands(commands());
        }
    }

    /// Core's built-in commands (`hae_core::commands::builtin_commands`, less `/learn`
    /// without its agent): popup rows, `Op::Command` or `Op::RunCommand` by their `run`.
    pub fn set_builtins(&mut self, commands: Vec<CommandDef>) {
        self.core_commands = commands;
        self.rebuild_commands();
    }

    /// The built-in a typed name answers to: the TUI's own first, then core's.
    pub(crate) fn builtin(&self, name: &str) -> Option<CommandDef> {
        crate::commands::find(name)
            .map(|c| c.def)
            .or_else(|| cmd::find(&self.core_commands, name).copied())
    }

    /// The connected server whose prompt the row `name` is.
    pub(crate) fn prompt_server(&self, name: &str) -> Option<&str> {
        let (server, prompt) = name.split_once(':')?;
        let (server, prompts) = self.offers.get_key_value(server)?;
        let connected = matches!(self.mcp.get(server), Some(McpStatus::Connected { .. }));
        // The engine offers no name of yours; this list may be newer than its answer.
        let yours = self.custom.iter().any(|c| c.name == name);
        (connected && !yours && prompts.iter().any(|p| p.name == prompt)).then_some(server)
    }

    /// The ask of a server's prompt closed: its message keeps the text that went, or the typed line
    /// is the person's again, as nothing was sent.
    fn server_prompt_answered(&mut self, request: &PermissionRequest, reply: &PermissionReply) {
        let text = |key: &str| request.metadata.get(key).and_then(|v| v.as_str());
        let typed = text("typed").unwrap_or_default();
        let words = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let line = words(typed);
        let at = (self.entries.iter())
            .rposition(|e| matches!(&e.block, Block::User(t) if words(t) == line));
        if matches!(reply, PermissionReply::Reject { .. }) {
            if let Some(at) = at {
                self.entries.remove(at);
            }
            if self.input.lines().iter().all(String::is_empty) {
                self.input = new_input();
                self.input.insert_str(typed);
                self.dismissed = Some(typed.to_owned());
            }
            self.notice("Nothing was sent.", false);
        } else {
            let block = Block::FromServer {
                server: text("server").unwrap_or_default().to_owned(),
                text: text("text").unwrap_or_default().to_owned(),
            };
            let at = at.map_or(self.entries.len(), |at| at + 1);
            self.entries.insert(at, Entry { block, cache: None });
        }
    }

    /// Popup rows, by group (built-ins, user commands, project commands, the prompts of connected
    /// servers), then by name.
    fn rebuild_commands(&mut self) {
        let tui = crate::commands::builtin_commands();
        let builtins = tui.iter().chain(&self.core_commands);
        let mut rows: Vec<(u8, CommandInfo)> = builtins
            .filter(|d| !d.hidden && d.surfaces.tui)
            .map(|d| (0, CommandInfo::of(d)))
            .collect();
        for c in &self.custom {
            if c.name.is_empty() || c.name.contains(char::is_whitespace) {
                continue;
            }
            // T42-009: a project row that looks like a built-in is never listed
            let defs: Vec<CommandDef> = tui.iter().chain(&self.core_commands).copied().collect();
            if c.project && cmd::shadowed(&defs, &c.name).is_some() {
                continue;
            }
            match self.builtin(&c.name) {
                Some(d) if d.class == Class::Prompt && !c.project => {
                    rows.retain(|(_, r)| r.name != d.name);
                    rows.push((0, c.clone()));
                }
                Some(_) => {}
                None => rows.push((if c.project { 2 } else { 1 }, c.clone())),
            }
        }
        for (server, prompts) in &self.offers {
            for p in prompts {
                let name = format!("{server}:{}", p.name);
                if self.prompt_server(&name).is_some() {
                    let row = CommandInfo {
                        name,
                        description: p.summary.clone(),
                        takes_args: !p.args.is_empty(),
                        project: false,
                        snippet: false,
                    };
                    rows.push((3, row));
                }
            }
        }
        rows.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        self.commands = rows.into_iter().map(|(_, c)| c).collect();
    }

    /// The popup's rows for the editor text now: one line starting with `/`, the name still
    /// being typed (no whitespace), hae idle, not dismissed; rows whose name starts with it.
    pub(crate) fn slash_rows(&self) -> Vec<&CommandInfo> {
        let [line] = self.input.lines() else {
            return Vec::new();
        };
        let idle = !self.busy && self.queued.is_empty() && self.front_request().is_none();
        match line.strip_prefix('/') {
            Some(typed)
                if idle
                    && !typed.contains(char::is_whitespace)
                    && self.dismissed.as_ref() != Some(line) =>
            {
                // `-` and `_` match each other; aliases are not listed (`/models` shows nothing)
                let typed = cmd::normalize(typed);
                self.commands
                    .iter()
                    .filter(|c| cmd::normalize(&c.name).starts_with(&typed))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// A key for the popup, when the last frame drew it and it still has rows. `None` lets the
    /// key through to the editor and the keymap.
    fn slash_key(&mut self, key: &KeyEvent) -> Option<Option<Op>> {
        if !self.slash_drawn || !key.modifiers.is_empty() {
            return None;
        }
        let rows = self.slash_rows();
        let count = rows.len();
        let selected = self.slash_selected.min(count.checked_sub(1)?);
        let row = rows[selected].clone();
        let line = self.input.lines()[0].clone();
        match key.code {
            KeyCode::Up => self.slash_selected = (selected + count - 1) % count,
            KeyCode::Down => self.slash_selected = (selected + 1) % count,
            KeyCode::Esc => self.dismissed = Some(line),
            KeyCode::Tab => self.complete(&row.name, " "),
            // Typed text that names a built-in (hidden ones too) is that built-in (T42-009).
            KeyCode::Enter if self.builtin(&line[1..]).is_some() => return Some(self.submit()),
            // A project command's text was chosen by the repository: never run on one key.
            KeyCode::Enter if row.project => self.complete(&row.name, " "),
            KeyCode::Enter if line[1..] == row.name => return Some(self.submit()),
            KeyCode::Enter if row.snippet => self.snippet_fill(&row.name),
            KeyCode::Enter if row.takes_args => self.complete(&row.name, " "),
            KeyCode::Enter => {
                self.complete(&row.name, "");
                return Some(self.submit());
            }
            _ => return None,
        }
        Some(None)
    }

    /// Replace the editor text with `/<name><end>`.
    fn complete(&mut self, name: &str, end: &str) {
        self.input = new_input();
        self.input.insert_str(format!("/{name}{end}"));
    }

    /// Show a resumed session's history before the first prompt (T29-002), as the blocks a live
    /// turn would have shown, tool rows already finished. Stored history has no tool error flag
    /// or edit diff, so those are not shown.
    pub fn restore(&mut self, history: &[Message]) {
        self.dirty = true;
        for message in history {
            match message {
                Message::System { .. } => {}
                // SA7a W13: a `/task` turn shows what the person typed, not the engine's sentence
                Message::User {
                    content,
                    attachments,
                    steer,
                    typed: line,
                } => {
                    // the engine's own message is no turn, and the person did not write it
                    if !*steer && !hae_protocol::text::starts_a_turn(content) {
                        continue;
                    }
                    let typed = hae_protocol::text::without_knowledge(content);
                    self.push(match hae_protocol::text::person_task(content) {
                        // the engine's words stand before a steer's
                        _ if *steer => {
                            let text = typed.split_once("</system-reminder>\n\n");
                            let text = text.map_or(typed, |(_, text)| text).to_owned();
                            Block::Panel(crate::attach::Panel::Steered(text))
                        }
                        _ if line.is_some() => Block::User(line.clone().unwrap_or_default()),
                        Some((agent, brief)) => Block::User(format!("/task @{agent} {brief}")),
                        None => Block::User(typed.to_owned()),
                    });
                    if let Some(p) = hae_protocol::text::server_prompt(content) {
                        self.push(Block::FromServer {
                            server: p.server.to_owned(),
                            text: p.sent.to_owned(),
                        });
                    }
                    if !attachments.is_empty() {
                        self.sent(attachments);
                    }
                }
                Message::Assistant {
                    content,
                    reasoning,
                    tool_calls,
                } => {
                    if let Some(text) = reasoning {
                        self.push(Block::Reasoning(text.clone()));
                    }
                    if let Some(text) = content {
                        self.push(Block::Assistant(text.clone()));
                    }
                    for call in tool_calls {
                        self.push(Block::Tool(Box::new(ToolRow::new(call.clone()))));
                    }
                }
                Message::Tool {
                    tool_call_id,
                    content,
                    is_error,
                    metadata,
                } => {
                    if let Some((row, cache)) = self.tool_row(tool_call_id) {
                        row.output = Some(content.clone());
                        // UI9 display data; absent in sessions written before 0.3.0
                        row.is_error = *is_error;
                        let text = |key: &str| metadata.get(key).and_then(|v| v.as_str());
                        row.title = text("title").map(str::to_owned);
                        row.diff = text("diff").map(str::to_owned);
                        row.exit = metadata.get("exit").and_then(|e| e.as_i64());
                        row.children = children_of(metadata);
                        row.picture = crate::attach::picture_of(metadata);
                        *cache = None;
                    }
                }
            }
        }
    }

    /// The terminal gained or lost focus: counts as a key event (T35-005).
    pub fn handle_focus(&mut self) {
        self.last_key = Some((self.clock)());
        self.dirty = true;
    }

    /// A mouse event: a wheel notch scrolls [`WHEEL`] lines (an overflowing dialog, else the
    /// transcript) and counts as a key event for the approve wait; any other mouse event is dropped.
    pub fn handle_mouse(&mut self, event: MouseEvent) {
        let up = match event.kind {
            MouseEventKind::ScrollUp => true,
            MouseEventKind::ScrollDown => false,
            _ => return,
        };
        self.last_key = Some((self.clock)());
        self.dirty = true;
        if self.map_shown() {
            return;
        }
        if self.trust_screen.is_none() && self.front_request().is_none() && self.rewind_wheel(up) {
            return;
        }
        if let Some(screen) = &mut self.trust_screen {
            let rows = screen.rows(&self.trust).len();
            screen.wheel(up, rows);
            return;
        }
        // `dialog_scroll` counts lines down from the top, `scroll` up from the bottom
        if self.front_view().is_some_and(|v| v.room > 0) {
            self.dialog_scroll = if up {
                self.dialog_scroll.saturating_sub(WHEEL)
            } else {
                self.dialog_scroll + WHEEL
            };
        } else if up {
            self.scroll = self.scroll.saturating_add(WHEEL);
        } else {
            self.scroll = self.scroll.saturating_sub(WHEEL);
        }
    }

    /// True once the user asked to quit (an `Op::Shutdown` was returned).
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Insert pasted text (bracketed paste) into the focused editor.
    pub fn handle_paste(&mut self, text: &str) {
        self.dirty = true;
        let now = (self.clock)();
        self.last_key = Some(now);
        if self.map_shown()
            && let Some(map) = &mut self.map
        {
            map.paste(text);
            return;
        }
        // Pasted text never decides on the trust screen and never reaches the editor behind it.
        if let Some(screen) = &mut self.trust_screen {
            screen.paste(now);
            return;
        }
        // TD6: a place has the keys; a paste does not reach the composer hidden behind it
        if (self.team_place.is_some() || self.rewind.picker.is_some())
            && self.front_request().is_none()
        {
            return;
        }
        // decided before the paste fills the composer: a paste never moves the keys
        self.settle_focus();
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        match &mut self.feedback {
            Some(fb) => fb.push_str(&text.replace('\n', " ")),
            None => {
                let before = self.input.lines().to_vec();
                if !self.paste_path(&text) {
                    self.input.insert_str(text);
                }
                self.text_changed(&before);
            }
        }
    }

    /// Handle one key press; returns the `Op` to send to the engine, if any.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Op> {
        let before = self.input.lines().to_vec();
        let op = self.key(key);
        self.text_changed(&before);
        op
    }

    /// The popup's selection and Esc hold only for the text they were made on.
    fn text_changed(&mut self, before: &[String]) {
        if self.input.lines() != before {
            self.slash_selected = 0;
            self.dismissed = None;
            self.attach_text_changed();
            self.rewind_text_changed();
        }
    }

    fn key(&mut self, key: KeyEvent) -> Option<Op> {
        // Judged against the state before this key; every key event, of any kind, restarts the wait.
        let live = self.approve_live();
        let now = (self.clock)();
        let action = self.keymap.action(&key);
        // The map takes every key while it is open and no ask waits (quitting still works).
        if self.map_shown() && action != Some(Action::Exit) {
            self.last_key = Some(now);
            self.dirty = true;
            if key.kind != KeyEventKind::Press {
                return None;
            }
            return self.map_key(&key);
        }
        // The trust screen takes every key while it is open (quitting still works).
        if self.trust_screen.is_some() && action != Some(Action::Exit) {
            self.last_key = Some(now);
            self.dirty = true;
            return self.trust_key(&key, now);
        }
        self.last_key = Some(now);
        if key.kind != KeyEventKind::Press {
            return None;
        }
        self.dirty = true;
        let first_esc = self.esc_taken();
        self.settle_focus();
        // Its own gesture (D14), under an ask too: the engine closes the cut step's asks.
        if action == Some(Action::Steer) && self.composer_shown() {
            return self.steer_key();
        }
        if let Some(request) = self.front_request() {
            let id = request.id.clone();
            let plan = is_plan(request);
            let question = is_question(request);
            // TD3 (§4.5), T103-001: an ask leaves the keys in the composer; Tab moves them to it
            // and back. A move restarts the approve wait from the next frame, so the keys that follow it are deliberate.
            if key.code == KeyCode::Tab && key.modifiers.is_empty() && self.feedback.is_none() {
                if let Some(f) = self.ask_focus.as_mut() {
                    f.keys = !f.keys;
                }
                if let Some(v) = self.dialog_view.as_mut() {
                    v.wait = true;
                    v.since = None;
                }
                return None;
            }
            if !self.ask_has_keys() {
                // The composer has the keys: a key typed for it never answers the ask; the mode
                // does not change under an open ask.
                if action == Some(Action::ModeCycle) {
                    return None;
                }
                // Not text: a tall ask is read from here too.
                let room = self.front_view().map_or(0, |v| v.room);
                if room > 0 && key.modifiers.is_empty() {
                    match key.code {
                        KeyCode::PageDown => {
                            self.dialog_scroll += room;
                            return None;
                        }
                        KeyCode::PageUp => {
                            self.dialog_scroll = self.dialog_scroll.saturating_sub(room);
                            return None;
                        }
                        _ => {}
                    }
                }
            } else {
                let room = self
                    .dialog_view
                    .as_ref()
                    .filter(|v| v.id == id)
                    .map_or(0, |v| v.room);
                let jump = matches!(action, Some(Action::MessagesFirst | Action::MessagesLast));
                let unmodified = key.modifiers.is_empty();
                if self.feedback.is_none() && unmodified && !jump {
                    match key.code {
                        // A plan's choices are a list: ↑↓ choose (§4.10).
                        KeyCode::Up if plan => self.move_choice(-1),
                        KeyCode::Down if plan => self.move_choice(1),
                        KeyCode::Left if !plan && !question => self.move_choice(-1),
                        KeyCode::Right if !plan && !question => self.move_choice(1),
                        KeyCode::Down if room > 0 => self.dialog_scroll += 1,
                        KeyCode::PageDown if room > 0 => self.dialog_scroll += room,
                        KeyCode::Up if room > 0 => {
                            self.dialog_scroll = self.dialog_scroll.saturating_sub(1);
                        }
                        KeyCode::PageUp if room > 0 => {
                            self.dialog_scroll = self.dialog_scroll.saturating_sub(room);
                        }
                        _ => {}
                    }
                    if matches!(
                        key.code,
                        KeyCode::Down
                            | KeyCode::PageDown
                            | KeyCode::Up
                            | KeyCode::PageUp
                            | KeyCode::Left
                            | KeyCode::Right
                    ) && (room > 0 || plan || matches!(key.code, KeyCode::Left | KeyCode::Right))
                    {
                        return None;
                    }
                }
                let reply = if self.feedback.is_none() && plan {
                    match self.plan_key(&key, live) {
                        Some(Ok(mode)) => {
                            self.replied.insert(id.clone());
                            self.change_mode(mode);
                            return Some(Op::SetMode {
                                mode,
                                approve: Some(id),
                            });
                        }
                        Some(Err(reply)) => Some(reply),
                        None => None,
                    }
                } else if self.feedback.is_none() && question {
                    self.question_key(&key, live)
                } else if question {
                    self.answer_key(&key)
                } else {
                    self.dialog_key(&key, live)
                };
                if let Some(reply) = reply {
                    self.replied.insert(id.clone());
                    self.feedback = None;
                    return Some(Op::PermissionReply {
                        request_id: id,
                        reply,
                    });
                }
                // Only global actions reach past an ask that has the keys.
                if !matches!(
                    action,
                    Some(
                        Action::Interrupt
                            | Action::Exit
                            | Action::PageUp
                            | Action::PageDown
                            | Action::MessagesFirst
                            | Action::MessagesLast
                    )
                ) {
                    return None;
                }
            }
        }
        if self.front_request().is_none()
            && let Some(op) = self.team_key(&key, action)
        {
            return op;
        }
        // A dialog over the picker takes the keys; the picker is back when it closes (§C).
        if self.front_request().is_none()
            && let Some(op) = self.picker_key(&key, action)
        {
            return op;
        }
        if self.front_request().is_none()
            && let Some(op) = self.resume_key(&key, action)
        {
            return op;
        }
        if self.front_request().is_none()
            && let Some(op) = self
                .help_key(&key, action)
                .or_else(|| self.web_log_key(&key, action))
        {
            return op;
        }
        if self.front_request().is_none()
            && let Some(op) = self.rewind_key(&key, action)
        {
            return op;
        }
        if let Some(op) = self.card_key(&key) {
            return Some(op);
        }
        if let Some(op) = self.slash_key(&key) {
            return op;
        }
        if self.front_request().is_none() && (self.at_key(&key) || self.replace_key(&key)) {
            return None;
        }
        // TD2 (§4.27): `[` `]` move between turns on an empty composer
        if self.turn_key(&key) {
            return None;
        }
        match action {
            Some(Action::Submit) if self.enter_rests() => None,
            Some(Action::Submit) => self.submit(),
            Some(Action::Newline) => {
                self.input.insert_newline();
                None
            }
            Some(Action::Interrupt) if !self.busy && self.evidence_open => {
                self.evidence_open = false;
                None
            }
            // a sent message can wait for its page or an ask before its turn starts
            Some(Action::Interrupt) if self.busy || self.attach.resolving => Some(Op::Interrupt),
            // RW7: twice, with nothing to stop, opens the list of `/rewind`
            Some(Action::Interrupt) => self.esc_idle(first_esc),
            Some(Action::Steer) => None,
            Some(Action::Evidence) => {
                self.evidence_open = !self.evidence_open;
                None
            }
            Some(Action::ModeCycle) => Some(self.cycle_mode()),
            Some(Action::AgentCycle) if !self.agent_shown() => None,
            Some(Action::AgentCycle) => {
                let next = match self.agents.iter().position(|a| *a == self.agent) {
                    Some(i) => self.agents[(i + 1) % self.agents.len()].clone(),
                    None => self.agents[0].clone(),
                };
                self.agent.clone_from(&next);
                Some(Op::SetAgent { name: next })
            }
            Some(Action::ThinkingToggle) => {
                self.thinking = !self.thinking;
                Some(Op::SetThinking {
                    enabled: self.thinking,
                })
            }
            Some(Action::DisplayThinking) => {
                if !self.toggle_focused_turn() {
                    self.toggle_display_thinking();
                }
                None
            }
            Some(Action::PageUp) => {
                self.scroll = self.scroll.saturating_add(self.page);
                None
            }
            Some(Action::PageDown) => {
                self.scroll = self.scroll.saturating_sub(self.page);
                None
            }
            // render clamps it to the top
            Some(Action::MessagesFirst) => {
                self.scroll = usize::MAX;
                None
            }
            Some(Action::MessagesLast) => {
                self.scroll = 0;
                self.td.focus = None;
                None
            }
            Some(Action::InputClear) if !self.input.is_empty() => {
                self.input = new_input();
                None
            }
            Some(Action::InputClear | Action::Exit) => self.shutdown(),
            // `?` on an empty message opens the keys (§4.13); in a message it is a `?`
            None if key.code == KeyCode::Char('?')
                && self.input.is_empty()
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.open_help();
                None
            }
            // RW7: right after going back; otherwise the key does what it did
            None if let Some(op) = self.redo_key(&key) => Some(op),
            None => {
                self.input.input(key);
                None
            }
        }
    }

    /// TKL, the card question (§6.3): Enter links the session to the card, Ctrl+N says no card, Esc
    /// leaves it for later; only on an empty editor with nothing over it and no turn running. No
    /// key of it is text, so a message is never taken for an answer (T103-001).
    fn card_key(&mut self, key: &KeyEvent) -> Option<Op> {
        if self.card_ask.is_none()
            || self.busy
            || !self.input.is_empty()
            || self.front_request().is_some()
            || self.picker.is_some()
            || self.resume.is_some()
            || self.evidence_open
        {
            return None;
        }
        let (card, confirmed) = match key.code {
            KeyCode::Enter if key.modifiers.is_empty() => {
                (self.card_ask.as_ref().map(|a| a.card.clone()), true)
            }
            KeyCode::Char('n') if key.modifiers == KeyModifiers::CONTROL => (None, true),
            KeyCode::Esc if key.modifiers.is_empty() => (None, false),
            _ => return None,
        };
        let ask = self.card_ask.take()?;
        let (name, command) = (ask.name(), ask.command());
        if card.is_some() {
            self.linked_card = Some(name.clone());
        }
        self.notice(
            &match (&card, confirmed) {
                (Some(_), _) => format!("Linked this session to card {name}."),
                (None, true) => format!("No card for this session. {command} links it after all."),
                (None, false) => format!("Later: {command} links this session at any time."),
            },
            false,
        );
        Some(Op::CardLink {
            request_id: Some(ask.request_id),
            card,
            confirmed,
        })
    }

    /// Ask keys: `o` once, `a` always (when offered), `r` reject, `f` reject with typed feedback, Enter the selected one.
    fn dialog_key(&mut self, key: &KeyEvent, live: bool) -> Option<PermissionReply> {
        if let Some(fb) = &mut self.feedback {
            match key.code {
                KeyCode::Enter => {
                    let text = fb.trim().to_owned();
                    return Some(PermissionReply::Reject {
                        feedback: (!text.is_empty()).then_some(text),
                    });
                }
                KeyCode::Esc => self.feedback = None,
                KeyCode::Backspace => {
                    fb.pop();
                }
                KeyCode::Char(c) => fb.push(c),
                _ => {}
            }
            return None;
        }
        // Enter acts on the selected choice, which starts on "don't" (§4.5).
        let own = |r: &&PermissionRequest| is_snippet(r) || is_attach(r) || is_server_prompt(r);
        let act = match key.code {
            KeyCode::Enter => self.selected()?.act,
            // AT6: these asks have two answers, by the keys their row shows and no other
            code if self.front_request().as_ref().is_some_and(own) => {
                let choices = self.choices(self.front_request()?);
                (choices.into_iter())
                    .find(|c| c.key.chars().next().map(KeyCode::Char) == Some(code))?
                    .act
            }
            KeyCode::Char('o' | '1') => Act::Once,
            KeyCode::Char('a' | '2') => Act::Always,
            KeyCode::Char('r' | '3') => Act::Reject,
            KeyCode::Char('f' | '4') => Act::Feedback,
            _ => return None,
        };
        // Approving needs the whole request on screen (T30-003), long enough with no key
        // (T32-001, T33-001), and no modifier (T33-003): Ctrl+O, Ctrl+A, Shift/Alt+Enter mean
        // something else. Enter is held to the same rule whatever it selects, so a held Enter
        // never answers the ask behind. A key before that is dropped.
        if (act.approves() || key.code == KeyCode::Enter) && (!live || !key.modifiers.is_empty()) {
            return None;
        }
        match act {
            Act::Once => Some(PermissionReply::Once),
            Act::Always if self.front_request().is_some_and(|r| !r.always.is_empty()) => {
                Some(PermissionReply::Always)
            }
            Act::Reject => Some(PermissionReply::Reject { feedback: None }),
            Act::Feedback => {
                self.feedback = Some(String::new());
                None
            }
            Act::Always | Act::Mode(_) => None,
        }
    }

    /// Plan keys: `m`, `e`, `a` (and `y` with `--yolo`) and Enter on the selected row approve in that mode, with
    /// the approve keys' wait and no modifier; `r` rejects, `f` opens the feedback editor. Digits
    /// do nothing: in the ordinary dialog `3` rejects, and a habit must not approve (§B5).
    fn plan_key(
        &mut self,
        key: &KeyEvent,
        live: bool,
    ) -> Option<Result<PermissionMode, PermissionReply>> {
        let act = match key.code {
            KeyCode::Enter => self.selected()?.act,
            KeyCode::Char('r') => Act::Reject,
            KeyCode::Char('f') => Act::Feedback,
            KeyCode::Char('m') => Act::Mode(PermissionMode::Manual),
            KeyCode::Char('e') => Act::Mode(PermissionMode::AcceptEdits),
            KeyCode::Char('a') => Act::Mode(PermissionMode::Auto),
            KeyCode::Char('y') if self.yolo => Act::Mode(PermissionMode::Yolo),
            _ => return None,
        };
        // Enter, and every start, waits as the approve keys do; `r` and `f` act at once.
        if (act.approves() || key.code == KeyCode::Enter) && (!live || !key.modifiers.is_empty()) {
            return None;
        }
        match act {
            Act::Mode(mode) => Some(Ok(mode)),
            Act::Reject => Some(Err(PermissionReply::Reject { feedback: None })),
            Act::Feedback => {
                self.feedback = Some(String::new());
                None
            }
            Act::Once | Act::Always => None,
        }
    }

    /// Question dialog keys: a digit picks that option (with the approve keys' wait and no
    /// modifier), `w` opens the answer editor, `r` cancels. Every reply is a `Reject`: answering
    /// approves nothing.
    fn question_key(&mut self, key: &KeyEvent, live: bool) -> Option<PermissionReply> {
        match key.code {
            KeyCode::Char('r') => Some(PermissionReply::Reject { feedback: None }),
            KeyCode::Char('w') => {
                self.feedback = Some(String::new());
                None
            }
            KeyCode::Char(c @ '1'..='4') if live && key.modifiers.is_empty() => {
                let options = question_options(self.front_request()?);
                let option = options.get(c as usize - '1' as usize)?;
                Some(PermissionReply::Reject {
                    feedback: Some(option.clone()),
                })
            }
            _ => None,
        }
    }

    /// The answer editor: as the feedback editor, except that an empty answer or a modified Enter
    /// sends nothing (cancelling is `r`).
    fn answer_key(&mut self, key: &KeyEvent) -> Option<PermissionReply> {
        let blank = self
            .feedback
            .as_ref()
            .is_some_and(|fb| fb.trim().is_empty());
        if key.code == KeyCode::Enter && (blank || !key.modifiers.is_empty()) {
            return None;
        }
        self.dialog_key(key, false)
    }

    /// Open the trust screen (`/trust`; `/mcp` with `Some(Mcp)`). Only the user's own typed
    /// command calls this: model text, hook output and queued prompts are never commands.
    pub(crate) fn open_trust(&mut self, filter: Option<TrustKind>) {
        self.trust_screen = Some(crate::trust::TrustScreen::new(filter));
        self.dirty = true;
    }

    /// Items waiting for the user's decision (the notice line and the `trust N` segment).
    pub(crate) fn trust_pending(&self) -> usize {
        (self.trust.iter())
            .filter(|e| e.status == TrustStatus::Pending)
            .count()
    }

    fn trust_key(&mut self, key: &KeyEvent, now: Instant) -> Option<Op> {
        let screen = self.trust_screen.as_mut()?;
        screen.needs_auth = needs_auth(&self.mcp);
        match screen.key(key, now, &self.trust) {
            crate::trust::Outcome::Nothing => None,
            crate::trust::Outcome::Close => {
                self.trust_screen = None;
                None
            }
            crate::trust::Outcome::Decide(op) => Some(op),
        }
    }

    pub(crate) fn submit(&mut self) -> Option<Op> {
        let text = self.input.lines().join("\n");
        let trimmed = text.trim().to_owned();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with('/') {
            // shortcut: slash commands typed mid-turn wait until it ends (stay in the editor),
            // except `Busy::Now` ones and what the engine answers beside a turn (T119-003; not
            // those the screen runs itself, as `/mcp` and `/skills`); plain prompts queue.
            let parsed = cmd::parse_slash(&trimmed);
            let builtin = parsed.and_then(|(name, _)| self.builtin(name));
            let beside = parsed.is_some_and(|(name, args)| {
                crate::commands::find(name).is_none()
                    && builtin.is_some_and(|d| {
                        d.run == Run::Engine
                            && (cmd::reads_only(d.name, args) || cmd::beside(d.name, args))
                    })
            });
            // RW7: while something runs or waits these say why they cannot
            if let (Some(def), Some((_, args))) = (builtin, parsed)
                && matches!(def.name, "rewind" | "undo" | "redo" | "retry")
            {
                return self.rewind_typed(&trimmed, def.name, args);
            }
            if self.busy && !beside && builtin.is_none_or(|d| d.busy != Busy::Now) {
                return None;
            }
            if let Some((name, args)) = cmd::parse_slash(&trimmed) {
                // `/help` alone: the keys place, which also finds commands (§4.13); with an
                // argument the engine answers
                if args.is_empty() && self.builtin(name).is_some_and(|d| d.name == "help") {
                    self.clear_input();
                    self.open_help();
                    return None;
                }
                if let Some(command) = crate::commands::find(name) {
                    let op = (command.run)(self, args)?;
                    self.clear_input();
                    return op;
                }
                // a user file replacing a `Prompt` built-in runs as a custom command
                let replaced = |d: &CommandDef| {
                    d.class == Class::Prompt && self.custom.iter().any(|c| c.name == name)
                };
                match builtin.filter(|d| !replaced(d)) {
                    // AT6: its answers are drawn, so it is asked from the tick, in turn
                    Some(def) if def.name == "snippet" => {
                        if self.snippet_typed(&trimmed, args) {
                            self.clear_input();
                        }
                        return None;
                    }
                    Some(def) if def.run == Run::Engine => {
                        self.clear_input();
                        if def.name == "btw" && !args.trim().is_empty() {
                            self.aside_asked(args);
                        } else if !self.busy {
                            // no turn: the engine's numbers do not count it
                            self.push(Block::Panel(crate::attach::Panel::Said(trimmed.clone())));
                        }
                        return Some(Op::Command {
                            name: def.name.to_owned(),
                            args: args.to_owned(),
                        });
                    }
                    Some(def) if def.run == Run::Turn => {
                        // `/task` alone lists the subagents
                        let lists = def.name == "task" && args.trim().is_empty();
                        if !lists && self.rewind_holds() {
                            return None;
                        }
                        self.clear_input();
                        self.push(match lists {
                            true => Block::Panel(crate::attach::Panel::Said(trimmed.clone())),
                            false => Block::User(trimmed.clone()),
                        });
                        self.person_task = def.name == "task" && !lists;
                        return Some(Op::RunCommand {
                            name: def.name.to_owned(),
                            arguments: args.to_owned(),
                            attachments: self.take_refs(&trimmed),
                        });
                    }
                    _ => {}
                }
            }
            if let Some(cmd) = trimmed.strip_prefix('/') {
                let (name, args) = cmd.split_once(char::is_whitespace).unwrap_or((cmd, ""));
                if !name.is_empty() {
                    if self.rewind_holds() {
                        return None;
                    }
                    self.clear_input();
                    self.push(Block::User(trimmed.clone()));
                    return Some(Op::RunCommand {
                        name: name.to_owned(),
                        arguments: args.trim().to_owned(),
                        attachments: self.take_refs(&trimmed),
                    });
                }
            }
        }
        self.send(trimmed)
    }

    /// Send `trimmed`, with what is attached, as a message of its own.
    pub(crate) fn send(&mut self, trimmed: String) -> Option<Op> {
        if self.rewind_holds() {
            return None;
        }
        self.clear_input();
        let attachments = self.take_refs(&trimmed);
        // Shown now only when nothing runs or waits ahead; otherwise at its `TurnStarted`.
        let shown = !self.busy && self.queued.is_empty();
        if shown {
            self.note_fetching(&trimmed, &attachments);
        }
        self.person_task = shown && self.at_subagent(&trimmed).is_some_and(|(_, _, file)| !file);
        self.queued.push_back((trimmed.clone(), shown));
        if shown {
            self.push(Block::User(trimmed.clone()));
        }
        Some(Op::UserInput {
            text: trimmed,
            attachments,
        })
    }

    pub(crate) fn clear_input(&mut self) {
        self.input = new_input();
        self.scroll = 0;
    }

    /// `/agent` without an argument, or `/model` with no room for the picker: the current value
    /// and the choices (T29-004).
    pub(crate) fn show_choices(&mut self, command: &str) {
        let text = match command {
            "model" => format!(
                "Model: {}. Available: {}. Change it with /model <id>.",
                self.model,
                self.models
                    .iter()
                    .map(|m| m.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => format!(
                "Agent: {}. Available: {}. Change it with /agent <name>.",
                self.agent,
                self.agents.join(", ")
            ),
        };
        self.notice(&text, false);
    }

    pub(crate) fn shutdown(&mut self) -> Option<Op> {
        self.quit = true;
        Some(Op::Shutdown)
    }

    /// ctrl+o with no turn in focus: folds every row that folds (the thinking, a read group, a
    /// diff, a command's output; TD2) while the thinking shows, else opens them all.
    pub(crate) fn toggle_display_thinking(&mut self) {
        self.show_thinking = !self.show_thinking;
        self.td.open = self.show_thinking;
        for e in &mut self.entries {
            e.cache = None;
        }
    }

    /// First request not yet answered locally: the one the dialog shows.
    /// Asks of the engine not answered yet: the status line's `N waits` with the trust items.
    pub(crate) fn asks_waiting(&self) -> usize {
        (self.pending.iter())
            .filter(|r| !self.replied.contains(&r.id))
            .count()
    }

    pub(crate) fn front_request(&self) -> Option<&PermissionRequest> {
        self.pending.iter().find(|r| !self.replied.contains(&r.id))
    }

    /// The last frame drew the front request and its end (T35-001). A request not drawn yet
    /// answers no, so a key meant for the previous dialog never approves the next one (T31-001).
    pub(crate) fn dialog_end_shown(&self) -> bool {
        self.front_view().is_some_and(|v| v.since.is_some())
    }

    /// The approve keys act: the end is shown and, when the request waits, has been for
    /// [`APPROVE_WAIT`] with no key event meanwhile (T32-001, T33-001).
    pub(crate) fn approve_live(&self) -> bool {
        self.front_view().is_some_and(|v| {
            v.since.is_some_and(|since| {
                let quiet_from = self.last_key.map_or(since, |k| k.max(since));
                !v.wait || (self.clock)().saturating_duration_since(quiet_from) >= APPROVE_WAIT
            })
        })
    }

    /// Waiting because a key arrived after the end was first shown: the wait restarted (T33-001).
    pub(crate) fn keys_restarted_wait(&self) -> bool {
        self.front_view()
            .is_some_and(|v| v.since.zip(self.last_key).is_some_and(|(s, k)| k > s))
            && !self.approve_live()
    }

    /// Whether a request first drawn now waits: it is drawn less than [`KEY_WINDOW`] after a key
    /// event (an answer, or typing ahead: T33-002).
    pub(crate) fn must_wait(&self) -> bool {
        self.last_key
            .is_some_and(|t| (self.clock)().saturating_duration_since(t) < KEY_WINDOW)
    }

    fn front_view(&self) -> Option<&DialogView> {
        let front = self.front_request()?;
        self.dialog_view.as_ref().filter(|v| v.id == front.id)
    }

    pub(crate) fn open_requests(&self) -> usize {
        self.pending
            .iter()
            .filter(|r| !self.replied.contains(&r.id))
            .count()
    }

    fn delta(&mut self, text: &str, reasoning: bool) {
        self.retry = None;
        if let Some(e) = self.entries.last_mut() {
            match &mut e.block {
                Block::Reasoning(buf) if reasoning => {
                    buf.push_str(text);
                    e.cache = None;
                    return;
                }
                Block::Assistant(buf) if !reasoning => {
                    buf.push_str(text);
                    e.cache = None;
                    return;
                }
                _ => {}
            }
        }
        let text = text.to_owned();
        self.push(if reasoning {
            Block::Reasoning(text)
        } else {
            Block::Assistant(text)
        });
    }

    pub(crate) fn push(&mut self, block: Block) {
        self.entries.push(Entry { block, cache: None });
    }

    /// A notice line before the first event (KRET: the expired knowledge rows' reminder).
    pub fn startup_notice(&mut self, text: &str) {
        self.notice(text, false);
    }

    pub(crate) fn notice(&mut self, text: &str, error: bool) {
        self.push(Block::Notice {
            text: text.to_owned(),
            error,
        });
    }

    fn tool_row(&mut self, call_id: &str) -> Option<(&mut ToolRow, &mut Cache)> {
        self.entries
            .iter_mut()
            .rev()
            .find_map(|e| match &mut e.block {
                Block::Tool(row) if row.call.id == call_id => Some((&mut **row, &mut e.cache)),
                _ => None,
            })
    }
}

/// The subagents' record of a `task` call's metadata (SUBAGENTS §4.4); empty for any other.
fn children_of(metadata: &serde_json::Value) -> Vec<serde_json::Value> {
    (metadata.get("children").and_then(|c| c.as_array()))
        .map(|c| c.iter().filter(|c| c.is_object()).cloned().collect())
        .unwrap_or_default()
}

/// The composer's placeholder while idle (§4.2, §4.4); `?` opens the keys (TD4).
pub(crate) const COMPOSER_HINT: &str = "Ask · / commands · @ files or subagents · ? keys";

/// What the empty screen says about the project (§4.2); every field is an engine fact, never
/// the model's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Project {
    /// The project's name: its root folder's.
    pub name: String,
    /// Where it stands, one fact each, joined by ` · ` (`main`, `last session yesterday`).
    pub facts: Vec<String>,
    /// One sentence of what hae knows here, when the knowledge store has been built.
    pub knows: Option<String>,
}

pub(crate) fn new_input() -> TextArea<'static> {
    let mut input = TextArea::default();
    input.set_cursor_line_style(ratatui::style::Style::new());
    input.set_wrap_mode(WrapMode::WordOrGlyph);
    input
}

/// MCP servers waiting for a sign-in (MC6): the trust screen offers Authenticate for them.
pub(crate) fn needs_auth(mcp: &BTreeMap<String, McpStatus>) -> std::collections::BTreeSet<String> {
    mcp.iter()
        .filter(|(_, s)| matches!(s, McpStatus::NeedsAuth { .. }))
        .map(|(name, _)| name.clone())
        .collect()
}

/// TKL: the proposer's open question (`CardProposed`, §6.3).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardAsk {
    pub request_id: String,
    /// The card key (`card:<host>/<owner>/<repo>#<n>`).
    pub card: String,
    /// Forge text: shown through `visible`.
    pub title: String,
    /// The proposer's strongest reason (§4.22 `because`); it names files, symbols and words of
    /// the team's work: shown through `visible`.
    pub reason: Option<String>,
}

impl CardAsk {
    /// The card's number on the forge; a team-only card has none.
    pub fn number(&self) -> Option<&str> {
        self.card.rsplit_once('#').map(|(_, n)| n)
    }

    /// The card in a sentence, cleaned: `#42`, or a team-only card's title in quotes (its key
    /// says nothing to a person; T96-011).
    pub fn name(&self) -> String {
        match self.number() {
            Some(n) => format!("#{}", hae_protocol::visible(n)),
            None => format!("\"{}\"", hae_protocol::visible(&self.title)),
        }
    }

    /// The command that links the session to it.
    pub fn command(&self) -> String {
        let card = self.number().unwrap_or(&self.card);
        format!("/card {}", hae_protocol::visible(card))
    }

    /// The notice that stays when the question goes unanswered (the typed `/card <n>`).
    pub fn fallback(&self) -> String {
        let title = match self.number() {
            Some(_) => format!(" \"{}\"", hae_protocol::visible(&self.title)),
            None => String::new(),
        };
        format!(
            "On card {}{title}? {} links this session; otherwise it stays a \"maybe\".",
            self.name(),
            self.command()
        )
    }
}

/// SB1 `[SA15]`: the status line's words for a mode that is not fully on; `None` when it is, or
/// when this process decided nothing (a library's own tests).
pub(crate) fn isolation_words(mode: Option<&hae_config::child::Mode>) -> Option<&'static str> {
    use hae_config::child::Mode;
    match mode? {
        Mode::Full => None,
        Mode::ProcessOnly(_) => Some("isolation partly on"),
        Mode::Off(_) => Some("isolation off"),
    }
}
