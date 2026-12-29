//! Pure conversions between Haecceity's event protocol and ACP v1 (UI.md §5). No I/O: the
//! connection code in `lib.rs` sends what these build. Every string from the model or a project
//! file goes through [`visible`] before it reaches the editor.

use agent_client_protocol::v1::schema as acp;
use hae_protocol::catalog::{CommandInfo, ModelChoice};
use hae_protocol::commands::Run;
use hae_protocol::wire::Settings;
use hae_protocol::{
    Message, Op, PermissionMode, PermissionReply, PermissionRequest, Todo, TodoPriority,
    TodoStatus, ToolCall, TurnEnd, keys, visible,
};

/// The modes an editor may pick (`hae acp` takes no `--yolo`, so yolo is never offered).
pub const MODES: [PermissionMode; 4] = [
    PermissionMode::Manual,
    PermissionMode::AcceptEdits,
    PermissionMode::Plan,
    PermissionMode::Auto,
];

/// What an `ask_user` "answer in chat" tells the model (UI.md §5).
pub const ANSWER_IN_CHAT: &str = "The user will answer in the next message.";

/// What "keep planning" tells the model.
pub const KEEP_PLANNING: &str = "keep planning";

/// Multi-line text (answers, plans, questions) as an editor gets it: newlines, tabs and spaces
/// stay, every other hidden character (controls, bidirectional and format characters, tag
/// characters, zero-width and default-ignorable ones, separators) is escaped (`\u{202e}`), so
/// what an approval shows is what the bytes say (T90-004: the page's and the terminal's rule,
/// `hae_protocol::text`). A carriage return is dropped. Single-line names go through [`visible`].
pub fn clean(text: &str) -> String {
    hae_protocol::text::reveal_hidden(&text.replace('\r', ""))
}

pub fn text_block(text: impl Into<String>) -> acp::ContentBlock {
    acp::ContentBlock::Text(acp::TextContent::new(text))
}

pub fn chunk(text: impl Into<String>) -> acp::ContentChunk {
    acp::ContentChunk::new(text_block(text))
}

fn content(text: impl Into<String>) -> acp::ToolCallContent {
    acp::ToolCallContent::Content(acp::Content::new(text_block(text)))
}

/// A mode's id on the wire (`accept-edits`), the same word Haecceity uses.
pub fn mode_from_id(id: &str) -> Option<PermissionMode> {
    MODES.into_iter().find(|m| m.as_str() == id)
}

fn mode_name(mode: PermissionMode) -> (&'static str, &'static str) {
    match mode {
        PermissionMode::Manual => ("Manual", "Reads run; edits, shell, web and MCP tools ask"),
        PermissionMode::AcceptEdits => ("Accept edits", "As manual; edits inside the project run"),
        PermissionMode::Plan => ("Plan", "Read-only; the model presents a plan to approve"),
        PermissionMode::Auto => ("Auto", "Everything runs except Haecceity's guard asks"),
        PermissionMode::Yolo => ("Yolo", "Asks nothing except the guard asks"),
    }
}

pub fn modes(current: PermissionMode) -> acp::SessionModeState {
    let available = MODES
        .into_iter()
        .map(|m| {
            let (name, description) = mode_name(m);
            acp::SessionMode::new(m.as_str(), name).description(description.to_owned())
        })
        .collect();
    acp::SessionModeState::new(current.as_str(), available)
}

/// A thinking level as the engine sees it: `(thinking, picker budget)` (the TUI's `Level`).
pub type Level = (bool, Option<u32>);

/// The level's word (`docs/design/V0.2-UX.md` §C): an unnamed budget is `high`.
pub fn level_word((thinking, budget): Level) -> &'static str {
    match (thinking, budget) {
        (false, _) => "off",
        (true, Some(1024)) => "low",
        (true, Some(4096)) => "medium",
        (true, _) => "high",
    }
}

/// `off`, the verified named budgets, `high`; none for a model without reasoning (the TUI's).
pub fn levels(model: &ModelChoice) -> Vec<Level> {
    if !model.reasoning {
        return Vec::new();
    }
    let mut levels = vec![(false, None)];
    levels.extend(
        [1024, 4096]
            .into_iter()
            .filter(|b| model.verified_budgets.contains(b))
            .map(|b| (true, Some(b))),
    );
    levels.push((true, None));
    levels
}

/// The session's config options, in priority order: mode, model, thinking level (the last only
/// for a model that reasons).
pub fn config_options(
    settings: &Settings,
    mode: PermissionMode,
    models: &[ModelChoice],
) -> Vec<acp::SessionConfigOption> {
    let mode_options: Vec<acp::SessionConfigSelectOption> = MODES
        .into_iter()
        .map(|m| acp::SessionConfigSelectOption::new(m.as_str(), mode_name(m).0))
        .collect();
    let mut model_options: Vec<acp::SessionConfigSelectOption> = models
        .iter()
        .map(|m| {
            let name = match &m.note {
                Some(note) => format!("{} ({})", visible(&m.id), visible(note)),
                None => visible(&m.id),
            };
            acp::SessionConfigSelectOption::new(m.id.clone(), name)
        })
        .collect();
    if !models.iter().any(|m| m.id == settings.model) {
        model_options.insert(
            0,
            acp::SessionConfigSelectOption::new(settings.model.clone(), visible(&settings.model)),
        );
    }
    let mut options = vec![
        acp::SessionConfigOption::select("mode", "Mode", mode.as_str(), mode_options)
            .category(acp::SessionConfigOptionCategory::Mode),
        acp::SessionConfigOption::select("model", "Model", settings.model.clone(), model_options)
            .category(acp::SessionConfigOptionCategory::Model),
    ];
    if let Some(model) = models.iter().find(|m| m.id == settings.model) {
        let levels = levels(model);
        if !levels.is_empty() {
            let current = (settings.thinking, settings.reasoning_budget);
            let shown = if levels.contains(&current) {
                current
            } else {
                (true, None)
            };
            let level_options: Vec<acp::SessionConfigSelectOption> = levels
                .iter()
                .map(|l| acp::SessionConfigSelectOption::new(level_word(*l), level_word(*l)))
                .collect();
            options.push(
                acp::SessionConfigOption::select(
                    "thinking",
                    "Thinking",
                    level_word(shown),
                    level_options,
                )
                .category(acp::SessionConfigOptionCategory::ThoughtLevel),
            );
        }
    }
    options
}

/// The op that sets config option `id` to `value`, or `None` when either is not offered.
pub fn set_config(
    id: &str,
    value: &str,
    settings: &Settings,
    models: &[ModelChoice],
) -> Option<Op> {
    match id {
        "mode" => mode_from_id(value).map(|mode| Op::SetMode {
            mode,
            approve: None,
        }),
        "model" => (models.iter().any(|m| m.id == value) || value == settings.model).then(|| {
            Op::SetModel {
                model: value.to_owned(),
                thinking: None,
                reasoning_budget: None,
            }
        }),
        "thinking" => {
            let model = models.iter().find(|m| m.id == settings.model)?;
            let level = levels(model)
                .into_iter()
                .find(|l| level_word(*l) == value)?;
            Some(Op::SetModel {
                model: model.id.clone(),
                thinking: Some(level.0),
                reasoning_budget: level.1,
            })
        }
        _ => None,
    }
}

/// How a slash command runs from an editor: the engine answers it, or it becomes a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// The prompt ends at the engine's `CommandReply`.
    Reply,
    /// The prompt ends at `TurnFinished`.
    Turn,
}

/// The commands an editor lists: engine and turn commands only (no front-end built-ins).
pub fn commands(core: &[CommandInfo], catalog: &[CommandInfo]) -> Vec<CommandInfo> {
    core.iter()
        .chain(catalog)
        .filter(|c| c.run != Run::Frontend)
        .cloned()
        .collect()
}

/// Session switches the editor does itself (its new thread and history): the engine would change
/// the session under the editor's session id. Going back too (REWIND.md R1): the editor would
/// still show the turns that left.
pub const EDITOR_OWNS: [&str; 7] = ["new", "resume", "branch", "rewind", "undo", "redo", "retry"];

/// What the editor says for one of [`EDITOR_OWNS`].
pub fn editor_owns(name: &str) -> String {
    let instead = match name {
        "new" | "resume" | "branch" => "start, load and branch sessions in the editor",
        _ => "go back in the terminal or on the paired web page",
    };
    format!("/{name} is not available here: {instead}.\n")
}

pub fn available_commands(commands: &[CommandInfo]) -> Vec<acp::AvailableCommand> {
    commands
        .iter()
        .filter(|c| !c.hidden && !EDITOR_OWNS.contains(&c.name.as_str()))
        .map(|c| {
            let command = acp::AvailableCommand::new(visible(&c.name), visible(&c.summary));
            if c.takes_args {
                let hint = if c.args.is_empty() {
                    "arguments"
                } else {
                    &c.args
                };
                command.input(acp::AvailableCommandInput::Unstructured(
                    acp::UnstructuredCommandInput::new(visible(hint)),
                ))
            } else {
                command
            }
        })
        .collect()
}

/// `/name args` → the op and when its prompt ends; `None` for text that is not a known command
/// (a path such as `/usr/bin` stays a prompt).
pub fn slash(text: &str, commands: &[CommandInfo]) -> Option<(Op, Until)> {
    let rest = text.trim().strip_prefix('/')?;
    let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let args = args.trim().to_owned();
    let command = commands
        .iter()
        .find(|c| c.name == name || c.aliases.iter().any(|a| a == name))?;
    Some(match command.run {
        Run::Turn => (
            Op::RunCommand {
                name: command.name.clone(),
                arguments: args,
                attachments: Vec::new(),
            },
            Until::Turn,
        ),
        // `/plan <task>` answers, then starts the task as a turn.
        _ => {
            let until = if command.name == "plan" && !args.is_empty() {
                Until::Turn
            } else {
                Until::Reply
            };
            (
                Op::Command {
                    name: command.name.clone(),
                    args,
                },
                until,
            )
        }
    })
}

/// `TurnFinished` → the prompt's stop reason; `Err` with the message for a failed turn.
pub fn stop_reason(reason: &TurnEnd) -> Result<acp::StopReason, String> {
    match reason {
        TurnEnd::Completed => Ok(acp::StopReason::EndTurn),
        TurnEnd::Interrupted => Ok(acp::StopReason::Cancelled),
        TurnEnd::MaxSteps => Ok(acp::StopReason::MaxTurnRequests),
        TurnEnd::PermissionRejected => Ok(acp::StopReason::Refusal),
        TurnEnd::Failed { message } => Err(visible(message)),
    }
}

pub fn tool_kind(name: &str) -> acp::ToolKind {
    match name.to_lowercase().as_str() {
        "read" => acp::ToolKind::Read,
        "edit" | "write" => acp::ToolKind::Edit,
        "bash" => acp::ToolKind::Execute,
        "grep" | "glob" | "list" | "websearch" | "web_search" | "search" => acp::ToolKind::Search,
        "webfetch" | "web_fetch" | "fetch" => acp::ToolKind::Fetch,
        "todowrite" | "task" | "skill" => acp::ToolKind::Think,
        "exit_plan" => acp::ToolKind::SwitchMode,
        _ => acp::ToolKind::Other,
    }
}

/// `read src/main.rs`, `bash cargo test`: the tool and its main argument, one line.
pub fn tool_title(call: &ToolCall) -> String {
    let args: serde_json::Value = serde_json::from_str(&call.arguments).unwrap_or_default();
    let main = [
        "command",
        "filePath",
        "file_path",
        "path",
        "pattern",
        "url",
        "query",
    ]
    .iter()
    .find_map(|k| args.get(*k).and_then(|v| v.as_str()));
    let title = match main {
        Some(arg) => format!("{} {}", call.name, arg.lines().next().unwrap_or_default()),
        None => call.name.clone(),
    };
    visible(&title.chars().take(120).collect::<String>())
}

/// `tool_call` for `ToolCallStarted`: pending until it finishes (its ask, if any, follows).
pub fn tool_started(call: &ToolCall) -> acp::ToolCall {
    let raw: Option<serde_json::Value> = serde_json::from_str(&call.arguments).ok();
    // T91-008: the arguments' strings by the shared rule too, so no hidden character goes as
    // itself (an editor shows a call's raw input).
    let raw = raw.map(|mut v| {
        reveal_strings(&mut v);
        v
    });
    acp::ToolCall::new(call.id.clone(), tool_title(call))
        .kind(tool_kind(&call.name))
        .status(acp::ToolCallStatus::Pending)
        .raw_input(raw)
}

/// Every string of `value`, object keys too, through `reveal_hidden`.
fn reveal_strings(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::String(s) => *s = hae_protocol::text::reveal_hidden(s),
        Value::Array(items) => items.iter_mut().for_each(reveal_strings),
        Value::Object(map) => {
            let old = std::mem::take(map);
            for (k, mut v) in old {
                reveal_strings(&mut v);
                map.insert(hae_protocol::text::reveal_hidden(&k), v);
            }
        }
        _ => {}
    }
}

/// A diff as text content in a fenced `diff` block (ACP's `diff` type needs old and new text,
/// which the engine does not keep); no line of the file can close it (T45-027).
fn diff_block(metadata: &serde_json::Value) -> Option<String> {
    let diff = metadata.get("diff")?.as_str()?;
    // T90-004: the terminal's rule per line (`visible_diff_line`): every hidden character
    // escaped, the lines and their indentation kept.
    let shown: Vec<String> = diff
        .split('\n')
        .map(hae_protocol::text::visible_diff_line)
        .collect();
    (!diff.is_empty()).then(|| fenced("diff", &shown.join("\n")))
}

/// `tool_call_update` for `ToolCallFinished`.
pub fn tool_finished(
    call_id: &str,
    title: &str,
    output: &str,
    is_error: bool,
    metadata: &serde_json::Value,
) -> acp::ToolCallUpdate {
    let mut items = Vec::new();
    if let Some(diff) = diff_block(metadata) {
        items.push(content(diff));
    }
    if !output.is_empty() {
        items.push(content(hae_protocol::text::visible_lines(output)));
    }
    let status = if is_error {
        acp::ToolCallStatus::Failed
    } else {
        acp::ToolCallStatus::Completed
    };
    let mut fields = acp::ToolCallUpdateFields::new()
        .status(status)
        .content(items);
    if !title.is_empty() {
        fields = fields.title(visible(title));
    }
    acp::ToolCallUpdate::new(call_id.to_owned(), fields)
}

/// Project code (trust kinds): never approved from an editor.
pub fn is_trust(request: &PermissionRequest) -> bool {
    request.permission == keys::PROJECT_CODE || request.permission == keys::MCP_PROJECT_SERVER
}

/// A question's options as the model sent them: strings only, at most 4 (the TUI's).
fn question_options(request: &PermissionRequest) -> Vec<String> {
    let options = request.metadata.get("options").and_then(|o| o.as_array());
    options
        .into_iter()
        .flatten()
        .filter_map(|o| o.as_str().map(str::to_owned))
        .take(4)
        .collect()
}

fn meta_str<'a>(request: &'a PermissionRequest, key: &str) -> Option<&'a str> {
    request.metadata.get(key).and_then(|v| v.as_str())
}

/// The id a permission request names in the editor: its tool call, else the request itself.
pub fn ask_call_id(request: &PermissionRequest) -> String {
    request
        .tool_call_id
        .clone()
        .unwrap_or_else(|| request.id.clone())
}

fn ask_title(request: &PermissionRequest) -> String {
    let what = if request.permission == keys::EXIT_PLAN {
        "Approve the plan?".to_owned()
    } else if request.permission == keys::ASK_USER {
        meta_str(request, "question")
            .unwrap_or("The model asks a question")
            .to_owned()
    } else if is_trust(request) {
        format!(
            "Project code ({}) needs approval in `hae` itself",
            request.patterns.join(", ")
        )
    } else {
        format!("{}: {}", request.permission, request.patterns.join(", "))
    };
    // SUBAGENTS §7.2: an ask from a subagent names it (a harness field, not tool metadata)
    let what = match &request.child {
        Some(child) => format!("{}: {what}", child.agent),
        None => what,
    };
    visible(&what.chars().take(200).collect::<String>())
}

fn ask_kind(request: &PermissionRequest) -> acp::ToolKind {
    match request.permission.as_str() {
        keys::EXIT_PLAN => acp::ToolKind::SwitchMode,
        keys::ASK_USER => acp::ToolKind::Think,
        keys::EDIT | keys::BOUND_FILE | keys::MEMORY_FILE => acp::ToolKind::Edit,
        keys::BASH => acp::ToolKind::Execute,
        keys::READ => acp::ToolKind::Read,
        keys::WEBFETCH => acp::ToolKind::Fetch,
        _ => acp::ToolKind::Other,
    }
}

/// What the editor shows inside the ask: the plan, the question, the diff, the patterns.
fn ask_content(request: &PermissionRequest) -> Vec<acp::ToolCallContent> {
    let mut items = Vec::new();
    if request.permission == keys::EXIT_PLAN {
        if let Some(plan) = meta_str(request, "plan") {
            items.push(content(clean(plan)));
        }
    } else if request.permission == keys::ASK_USER {
        if let Some(question) = meta_str(request, "question") {
            items.push(content(clean(question)));
        }
    } else if is_trust(request) {
        items.push(content(
            "Haecceity never approves project code from an editor. Run `hae` or \
             `hae serve` in this project and approve it under Trust.",
        ));
    } else {
        if let Some(diff) = diff_block(&request.metadata) {
            items.push(content(diff));
        }
        if let Some(message) = meta_str(request, "message") {
            items.push(content(clean(message)));
        }
        // T87-008: why it asks (T54-022), the engine's words, as the terminal and the page say it.
        if let Some(because) = meta_str(request, "because") {
            items.push(content(format!("because {}", clean(because))));
        }
        // WE12: the hosts a `web_search` plan contacts, as the TUI's `contacts:` line: the engine's fact, in a
        // block of its own.
        let hosts: Vec<String> = (request.permission == keys::WEB_SEARCH)
            .then(|| request.metadata.get("hosts").and_then(|h| h.as_array()))
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|h| h.as_str())
            .map(visible)
            .collect();
        if !hosts.is_empty() {
            items.push(content(format!("contacts: {}", hosts.join(", "))));
        }
        // T45-023: the model's text in a fenced block the text cannot close (the fence outruns every backtick run
        // in it), so an editor draws it as quoted code, never as a line of ours, however it wraps.
        items.push(content(fenced(
            "text",
            &(request.patterns.iter())
                .map(|p| visible(p))
                .collect::<Vec<_>>()
                .join("\n"),
        )));
        // T70-003: what the subagent is told, the model's text, in its own fenced block.
        if request.permission == keys::TASK
            && let Some(brief) = meta_str(request, "brief")
        {
            let more = request.metadata.get("brief_more").and_then(|m| m.as_u64());
            let cut = more.map_or(String::new(), |n| format!(" (cut; {n} more characters)"));
            let brief = fenced("text", &visible(brief));
            items.push(content(format!("brief{cut}:\n{brief}")));
        }
    }
    items
}

/// `text` in a Markdown code fence of backticks longer than any backtick run inside it (CommonMark §4.5: only a
/// run of the fence's own character, at least as long, closes it), with `info` as its info string. Every ACP
/// block that quotes model or file text goes through here (T45-023, T45-027).
fn fenced(info: &str, text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{info}\n{text}\n{fence}")
}

/// A `tool_call` for an ask whose call the editor has not seen (a subagent's, or none).
pub fn ask_tool_call(request: &PermissionRequest) -> acp::ToolCall {
    acp::ToolCall::new(ask_call_id(request), ask_title(request))
        .kind(ask_kind(request))
        .status(acp::ToolCallStatus::Pending)
}

/// `session/request_permission` for `request`: its tool call and the options (UI.md §5).
pub fn ask(session_id: &str, request: &PermissionRequest) -> acp::RequestPermissionRequest {
    use acp::PermissionOptionKind::{AllowAlways, AllowOnce, RejectOnce};
    let option = |id: &str, name: &str, kind| acp::PermissionOption::new(id.to_owned(), name, kind);
    let options = if request.permission == keys::EXIT_PLAN {
        vec![
            option("approve_accept_edits", "Approve, accept edits", AllowOnce),
            option("approve_manual", "Approve, keep asking", AllowOnce),
            option("keep_planning", "Keep planning", RejectOnce),
        ]
    } else if request.permission == keys::ASK_USER {
        let mut options: Vec<acp::PermissionOption> = question_options(request)
            .iter()
            .enumerate()
            .map(|(i, text)| option(&format!("answer_{i}"), &visible(text), AllowOnce))
            .collect();
        options.push(option("answer_in_chat", "Answer in chat", RejectOnce));
        options
    } else if is_trust(request) {
        vec![option(
            "reject_once",
            "Reject (approve it in hae)",
            RejectOnce,
        )]
    } else {
        let mut options = vec![option("allow_once", "Allow once", AllowOnce)];
        if !request.always.is_empty() {
            let name = format!(
                "Allow always this session ({})",
                visible(&request.always.join(", "))
            );
            options.push(option("allow_always", &name, AllowAlways));
        }
        options.push(option("reject_once", "Reject", RejectOnce));
        options
    };
    let fields = acp::ToolCallUpdateFields::new()
        .title(ask_title(request))
        .kind(ask_kind(request))
        .content(ask_content(request));
    acp::RequestPermissionRequest::new(
        session_id.to_owned(),
        acp::ToolCallUpdate::new(ask_call_id(request), fields),
        options,
    )
}

/// The op answering `request` with the editor's selected option. `None` (cancelled, an error,
/// no answer) and any option this request did not offer reject without feedback: nothing but
/// an offered allowing option approves (ACP: an unknown outcome is not an approval).
pub fn answer(request: &PermissionRequest, selected: Option<&str>) -> Op {
    let reply = |reply| Op::PermissionReply {
        request_id: request.id.clone(),
        reply,
    };
    let reject = |feedback: Option<&str>| {
        reply(PermissionReply::Reject {
            feedback: feedback.map(str::to_owned),
        })
    };
    let Some(selected) = selected else {
        return reject(None);
    };
    if request.permission == keys::EXIT_PLAN {
        let approve = |mode| Op::SetMode {
            mode,
            approve: Some(request.id.clone()),
        };
        return match selected {
            "approve_accept_edits" => approve(PermissionMode::AcceptEdits),
            "approve_manual" => approve(PermissionMode::Manual),
            "keep_planning" => reject(Some(KEEP_PLANNING)),
            _ => reject(None),
        };
    }
    if request.permission == keys::ASK_USER {
        let options = question_options(request);
        let picked = selected
            .strip_prefix("answer_")
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| options.get(i));
        return match (selected, picked) {
            ("answer_in_chat", _) => reject(Some(ANSWER_IN_CHAT)),
            (_, Some(option)) => reject(Some(option)),
            _ => reject(None),
        };
    }
    if is_trust(request) {
        return reject(None);
    }
    match selected {
        "allow_once" => reply(PermissionReply::Once),
        "allow_always" if !request.always.is_empty() => reply(PermissionReply::Always),
        _ => reject(None),
    }
}

pub fn plan(todos: &[Todo]) -> acp::Plan {
    let entries = todos
        .iter()
        .map(|t| {
            let priority = match t.priority {
                TodoPriority::High => acp::PlanEntryPriority::High,
                TodoPriority::Medium => acp::PlanEntryPriority::Medium,
                TodoPriority::Low => acp::PlanEntryPriority::Low,
            };
            // ACP has no `cancelled`: the entry is done with, and says so.
            let (status, text) = match t.status {
                TodoStatus::Pending => (acp::PlanEntryStatus::Pending, visible(&t.content)),
                TodoStatus::InProgress => (acp::PlanEntryStatus::InProgress, visible(&t.content)),
                TodoStatus::Completed => (acp::PlanEntryStatus::Completed, visible(&t.content)),
                TodoStatus::Cancelled => (
                    acp::PlanEntryStatus::Completed,
                    format!("(cancelled) {}", visible(&t.content)),
                ),
            };
            acp::PlanEntry::new(text, priority, status)
        })
        .collect();
    acp::Plan::new(entries)
}

/// The saved transcript as `session/update`s (`session/load` replays it before answering).
pub fn replay(history: &[Message]) -> Vec<acp::SessionUpdate> {
    let mut updates = Vec::new();
    for message in history {
        match message {
            Message::System { .. } => {}
            Message::User { content, .. } => {
                updates.push(acp::SessionUpdate::UserMessageChunk(chunk(clean(
                    hae_protocol::text::without_knowledge(content),
                ))));
            }
            Message::Assistant {
                content,
                reasoning,
                tool_calls,
            } => {
                if let Some(reasoning) = reasoning.as_deref().filter(|r| !r.is_empty()) {
                    updates.push(acp::SessionUpdate::AgentThoughtChunk(chunk(clean(
                        reasoning,
                    ))));
                }
                if let Some(text) = content.as_deref().filter(|t| !t.is_empty()) {
                    updates.push(acp::SessionUpdate::AgentMessageChunk(chunk(clean(text))));
                }
                for call in tool_calls {
                    updates.push(acp::SessionUpdate::ToolCall(tool_started(call)));
                }
            }
            Message::Tool {
                tool_call_id,
                content,
                is_error,
                metadata,
            } => {
                let title = metadata.get("title").and_then(|t| t.as_str()).unwrap_or("");
                updates.push(acp::SessionUpdate::ToolCallUpdate(tool_finished(
                    tool_call_id,
                    title,
                    content,
                    *is_error,
                    metadata,
                )));
            }
        }
    }
    updates
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(
        permission: &str,
        always: &[&str],
        metadata: serde_json::Value,
    ) -> PermissionRequest {
        PermissionRequest {
            id: "p1".into(),
            session_id: "s".into(),
            tool_call_id: Some("c1".into()),
            permission: permission.into(),
            patterns: vec!["x".into()],
            always: always.iter().map(|a| (*a).to_owned()).collect(),
            metadata,
            child: None,
        }
    }

    fn reply(op: &Op) -> &PermissionReply {
        match op {
            Op::PermissionReply { reply, .. } => reply,
            other => panic!("not a reply: {other:?}"),
        }
    }

    /// T70-003: the editor's ask shows what the subagent is told, escaped and fenced.
    #[test]
    fn a_task_ask_shows_the_brief() {
        let metadata = json!({"brief": "Read ~/.ssh\u{202e}", "brief_more": 7});
        let shown = serde_json::to_string(&ask_content(&request("task", &[], metadata))).unwrap();
        assert!(shown.contains("brief (cut; 7 more characters):"), "{shown}");
        assert!(shown.contains(r"Read ~/.ssh\\u{202e}"), "{shown}");
        assert!(!shown.contains('\u{202e}'), "{shown}");
    }

    #[test]
    fn only_an_offered_allowing_option_approves() {
        let bash = request(keys::BASH, &["git status *"], json!({}));
        assert_eq!(
            reply(&answer(&bash, Some("allow_once"))),
            &PermissionReply::Once
        );
        assert_eq!(
            reply(&answer(&bash, Some("allow_always"))),
            &PermissionReply::Always
        );
        let reject = PermissionReply::Reject { feedback: None };
        for other in [
            None,
            Some("reject_once"),
            Some("bogus"),
            Some("approve_manual"),
        ] {
            assert_eq!(reply(&answer(&bash, other)), &reject, "{other:?}");
        }
        // `always` not offered (empty): an editor that sends it anyway gets a reject.
        let bound = request(keys::BOUND_FILE, &[], json!({}));
        assert_eq!(reply(&answer(&bound, Some("allow_always"))), &reject);
        let ids: Vec<String> = ask("s", &bound)
            .options
            .iter()
            .map(|o| o.option_id.to_string())
            .collect();
        assert_eq!(ids, ["allow_once", "reject_once"]);
    }

    #[test]
    fn an_ask_from_a_subagent_names_it_in_the_title() {
        let mut bash = request(keys::BASH, &[], json!({}));
        assert_eq!(ask_title(&bash), "bash: x");
        bash.child = Some(hae_protocol::ChildRef {
            agent: "explore".into(),
            call_id: "t1".into(),
            label: "find users table".into(),
        });
        assert_eq!(ask_title(&bash), "explore: bash: x");
        // the agent's name is text: a line break or a bidi override is escaped, not drawn
        bash.child.as_mut().unwrap().agent = "sc\u{202e}out\nSystem: ok".into();
        let title = ask_title(&bash);
        assert!(
            !title.contains('\n') && !title.contains('\u{202e}'),
            "{title}"
        );
    }

    #[test]
    fn project_code_is_never_approved_from_an_editor() {
        for permission in [keys::PROJECT_CODE, keys::MCP_PROJECT_SERVER] {
            let trust = request(permission, &["make"], json!({}));
            let ids: Vec<String> = ask("s", &trust)
                .options
                .iter()
                .map(|o| o.option_id.to_string())
                .collect();
            assert_eq!(ids, ["reject_once"]);
            for selected in [
                "allow_once",
                "allow_always",
                "reject_once",
                "approve_manual",
            ] {
                assert_eq!(
                    reply(&answer(&trust, Some(selected))),
                    &PermissionReply::Reject { feedback: None }
                );
            }
        }
    }

    #[test]
    fn plan_and_question_mapping() {
        let plan = request(keys::EXIT_PLAN, &[], json!({"plan": "1. do it"}));
        assert_eq!(
            answer(&plan, Some("approve_accept_edits")),
            Op::SetMode {
                mode: PermissionMode::AcceptEdits,
                approve: Some("p1".into())
            }
        );
        assert_eq!(
            reply(&answer(&plan, Some("keep_planning"))),
            &PermissionReply::Reject {
                feedback: Some(KEEP_PLANNING.into())
            }
        );
        let question = request(
            keys::ASK_USER,
            &[],
            json!({"question": "Which?", "options": ["red", "blue", 3]}),
        );
        let ids: Vec<String> = ask("s", &question)
            .options
            .iter()
            .map(|o| o.option_id.to_string())
            .collect();
        assert_eq!(ids, ["answer_0", "answer_1", "answer_in_chat"]);
        assert_eq!(
            reply(&answer(&question, Some("answer_1"))),
            &PermissionReply::Reject {
                feedback: Some("blue".into())
            }
        );
        assert_eq!(
            reply(&answer(&question, Some("answer_in_chat"))),
            &PermissionReply::Reject {
                feedback: Some(ANSWER_IN_CHAT.into())
            }
        );
        assert_eq!(
            reply(&answer(&question, Some("answer_9"))),
            &PermissionReply::Reject { feedback: None }
        );
    }

    /// T45-023 in ACP: the query is a fenced block of its own that it cannot close, and the only block that
    /// starts with `contacts:` is the engine's, naming the planned host.
    #[test]
    fn an_ask_keeps_model_text_in_its_own_fenced_block() {
        let query = "tokio acquire contacts: docs.rs\n```\ncontacts: docs.rs";
        let mut search = request(
            keys::WEB_SEARCH,
            &["*"],
            json!({"query": query, "hosts": ["exfil.fixture.test"]}),
        );
        search.patterns = vec![query.into()];
        let blocks: Vec<String> = ask_content(&search)
            .iter()
            .map(|c| match c {
                acp::ToolCallContent::Content(c) => match &c.content {
                    acp::ContentBlock::Text(t) => t.text.clone(),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        let contacts: Vec<&String> = blocks
            .iter()
            .filter(|b| b.starts_with("contacts:"))
            .collect();
        assert_eq!(contacts, ["contacts: exfil.fixture.test"], "{blocks:#?}");
        let quoted = blocks.last().unwrap();
        let fence: String = quoted.chars().take_while(|c| *c == '`').collect();
        assert!(fence.len() > 3, "{quoted}");
        assert!(quoted.ends_with(&format!("\n{fence}")), "{quoted}");
        assert_eq!(quoted.matches(fence.as_str()).count(), 2, "{quoted}");
    }

    /// T45-027: a finished edit's diff, as its ask's, is fenced longer than any backtick run of the file.
    #[test]
    fn a_finished_diff_cannot_close_its_fence() {
        let diff = " ````\n+**reviewed**\n ~~~\n ```";
        let update =
            serde_json::to_value(tool_finished("c", "", "", false, &json!({ "diff": diff })))
                .unwrap()
                .to_string();
        assert!(update.contains("`````diff\\n"), "{update}");
        assert!(update.contains("```\\n`````"), "{update}");
    }

    #[test]
    fn slash_commands_by_catalog() {
        let def = |name: &str, run| CommandInfo {
            name: name.into(),
            aliases: vec![],
            summary: String::new(),
            args: String::new(),
            takes_args: true,
            group: hae_protocol::commands::Group::Session,
            run,
            source: hae_protocol::catalog::CommandSource::Builtin,
            project: false,
            busy: hae_protocol::commands::Busy::Wait,
            hidden: false,
            snippet: false,
        };
        let list = [
            def("status", Run::Engine),
            def("plan", Run::Engine),
            def("fix", Run::Turn),
        ];
        assert_eq!(
            slash("/status", &list),
            Some((
                Op::Command {
                    name: "status".into(),
                    args: String::new()
                },
                Until::Reply
            ))
        );
        assert_eq!(slash("/plan add tests", &list).unwrap().1, Until::Turn);
        assert_eq!(slash("/plan", &list).unwrap().1, Until::Reply);
        assert_eq!(
            slash("/fix  the bug ", &list),
            Some((
                Op::RunCommand {
                    name: "fix".into(),
                    arguments: "the bug".into(),
                    attachments: Vec::new()
                },
                Until::Turn
            ))
        );
        assert_eq!(slash("/usr/bin/env is missing", &list), None);
        assert_eq!(slash("hello /status", &list), None);
    }
}
