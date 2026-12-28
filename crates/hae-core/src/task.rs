//! The `task` tool: delegate one self-contained task to a subagent, which runs in its own
//! context and returns only its final answer (design `docs/design/V0.1-EXTENSIONS.md` §B3).
//! Also `exit_plan`, the other engine-registered tool: present a plan in plan mode
//! (`docs/design/V0.2.1.md` §B5).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use hae_config::AgentMode;
use hae_protocol::{AgentEvent, PermissionAction, PermissionMode, ToolDefinition, TurnEnd, keys};
use hae_tools::{
    PermissionAsk, Tool, ToolContext, ToolError, ToolOutput, TruncateDirection, truncate_output,
};
use serde_json::json;
use tokio::sync::mpsc;

use crate::permission::{MAX_TRUST_ASK, ModeCell};
use crate::run::{ChildContext, add_usage, lock};
use crate::verdict::tag;
use crate::{AgentProfile, evaluate};

/// Steps of a subagent whose agent sets none.
pub(crate) const DEFAULT_SUBAGENT_STEPS: u32 = 50;
/// Longest agent description listed in the tool description.
const MAX_AGENT_DESCRIPTION: usize = 200;
/// Characters of `prompt` in the row title when the call has no `description`.
const TITLE_PROMPT_CHARS: usize = 40;
const DESCRIPTION: &str = "Run a subagent: a separate agent with its own context and tools that does one self-contained task and returns only its final answer. Use it when the work needs many tool calls but the result is short, such as searching a large codebase or reviewing a change. Do not use it for one file read or one search. The subagent cannot see this conversation: put everything it needs in `prompt`, including what it must report back. Its answer is not shown to the user; summarize it yourself.";

/// `(name, description)` of the agents `caller` may delegate to: mode `subagent` or `all`, not
/// hidden, not the caller, not denied by the caller's `task` rule for their name. Disabled
/// agents are already gone from `agents`.
pub(crate) fn delegatable(
    agents: &BTreeMap<String, AgentProfile>,
    caller: &AgentProfile,
) -> Vec<(String, String)> {
    agents
        .values()
        .filter(|a| {
            a.mode != AgentMode::Primary
                && !a.hidden
                && a.name != caller.name
                && evaluate(keys::TASK, &a.name, &[&caller.permission]) != PermissionAction::Deny
        })
        .map(|a| {
            let description = a.description.as_deref().unwrap_or("");
            (
                a.name.clone(),
                description.chars().take(MAX_AGENT_DESCRIPTION).collect(),
            )
        })
        .collect()
}

/// Registered per step by `build_request` while [`delegatable`] lists an agent.
pub(crate) struct TaskTool {
    pub ctx: ChildContext,
    pub agents: Vec<(String, String)>,
}

impl Tool for TaskTool {
    fn name(&self) -> &str {
        keys::TASK
    }

    fn definition(&self) -> ToolDefinition {
        let mut description = format!("{DESCRIPTION}\n\nAgents (`subagent_type`):");
        for (name, text) in &self.agents {
            description.push_str(&format!("\n- {name}"));
            if !text.is_empty() {
                description.push_str(&format!(": {text}"));
            }
        }
        let names: Vec<&str> = self.agents.iter().map(|(n, _)| n.as_str()).collect();
        ToolDefinition {
            name: keys::TASK.to_owned(),
            description,
            parameters: json!({
                "type": "object",
                "properties": {
                    "description": { "type": "string", "description": "Optional: a short (3-5 words) description of the task" },
                    "prompt": { "type": "string", "description": "The complete task for the agent, and what to report back" },
                    "subagent_type": { "type": "string", "enum": names, "description": "Which agent runs the task" }
                },
                "required": ["prompt", "subagent_type"]
            }),
        }
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let agent = args["subagent_type"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let prompt = args["prompt"].as_str().unwrap_or_default().to_owned();
            let label = match args["description"].as_str() {
                Some(d) if !d.trim().is_empty() => d.to_owned(),
                _ => prompt.chars().take(TITLE_PROMPT_CHARS).collect(),
            };
            ctx.permissions
                .ask(PermissionAsk {
                    permission: keys::TASK.to_owned(),
                    patterns: vec![agent.clone()],
                    always: vec![agent.clone()],
                    metadata: json!({ "agent": agent, "description": label }),
                })
                .await?;
            // Parallel calls queue here; the permit is held until the child's run ends.
            let _permit = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
                permit = self.ctx.subagents.acquire() => {
                    permit.map_err(|e| ToolError::Failed(e.to_string()))?
                }
            };
            let run = self
                .ctx
                .run(&ctx.call_id, &agent, prompt, &ctx.cancel)
                .await;
            add_usage(&mut lock(&self.ctx.usage), run.usage);
            let status = match run.end {
                TurnEnd::Completed => "completed",
                TurnEnd::MaxSteps => "max_steps",
                TurnEnd::Failed { message } => {
                    return Err(ToolError::Failed(format!(
                        "Subagent {agent} failed: {message}"
                    )));
                }
                TurnEnd::Interrupted => return Err(ToolError::Cancelled),
                TurnEnd::PermissionRejected => return Err(ToolError::Rejected { feedback: None }),
            };
            let answer = truncate_output(
                &run.answer,
                &ctx.limits,
                TruncateDirection::Head,
                &ctx.spill_dir,
            )
            .unwrap_or(run.answer);
            // The child's verdict, so a child that changed nothing or failed is not a plain answer.
            let evidence = run
                .evidence
                .map(|e| format!(" evidence=\"{}\"", tag(&e)))
                .unwrap_or_default();
            Ok(ToolOutput {
                title: format!("{agent}: {label}"),
                output: format!(
                    "<task agent=\"{agent}\" status=\"{status}\"{evidence}>\n{answer}\n</task>"
                ),
                metadata: json!({
                    "session_id": run.session_id,
                    "agent": agent,
                    "steps": run.steps,
                    "usage": run.usage,
                }),
            })
        })
    }
}

/// Plan-mode state shared by the engine, `exit_plan`, `ask_user` and the mode switch
/// (V0.2.1-PLAN-FIX §3, §5).
#[derive(Default)]
pub(crate) struct Planning {
    /// When the running turn started (T75-004); a subagent shares its caller's.
    pub turn_since: Mutex<Option<std::time::SystemTime>>,
    /// Project-relative files tool calls changed since plan mode was entered, at most 32;
    /// cleared when it is left.
    changes: Mutex<Vec<String>>,
    /// Questions answered in the running turn.
    questions: AtomicU32,
    /// The running turn showed the files-changed notice.
    warned: AtomicBool,
}

/// Answered `ask_user` questions per turn (V0.2.1-ASK-USER §3), not configurable.
const MAX_QUESTIONS_PER_TURN: u32 = 3;

impl Planning {
    pub fn record(&self, changed: &[String]) {
        let mut changes = lock(&self.changes);
        for path in changed {
            if changes.len() < 32 && !changes.contains(path) {
                changes.push(path.clone());
            }
        }
    }

    pub fn left_plan(&self) {
        lock(&self.changes).clear();
    }

    pub fn turn_started(&self) {
        *lock(&self.turn_since) = Some(std::time::SystemTime::now());
        self.questions.store(0, Ordering::SeqCst);
        self.warned.store(false, Ordering::SeqCst);
    }
}

/// A line of `plan` is a numbered step (`1. …`, `2) …`).
fn has_numbered_step(plan: &str) -> bool {
    plan.lines().any(|line| {
        let rest = line
            .trim_start()
            .trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < line.trim_start().len()
            && (rest.starts_with(". ")
                || rest.starts_with(") ")
                || rest.starts_with(".\t")
                || rest.starts_with(")\t"))
    })
}

/// Registered per step by `build_request` in plan mode, top level only. Its ask always shows a
/// dialog (`PermissionManager`'s forced asks); the plan dialog approves it with `Op::SetMode`.
pub(crate) struct ExitPlanTool {
    pub mode: ModeCell,
    /// Cleared on approval: the tool result already tells the model plan mode is off.
    pub told_plan: Arc<AtomicBool>,
    pub planning: Arc<Planning>,
    pub events: mpsc::Sender<AgentEvent>,
    /// Nobody can approve: the run ends with the call (T108-003).
    pub alone: bool,
}

impl Tool for ExitPlanTool {
    fn name(&self) -> &str {
        keys::EXIT_PLAN
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: keys::EXIT_PLAN.to_owned(),
            description: if self.alone {
                "End this run with your plan. Nobody approves it here and nothing you write after it is seen, so `plan` holds everything the request asks for: the steps not yet done (the files to create or change, numbered steps, how to check the result) and any answer or briefing it asks for beside them. Not for a question: write its answer instead of calling this. Never describe work already done."
            } else {
                "Present your plan to the user and wait for approval. Call it once, after reading and before doing anything. The plan lists steps not yet done: the files to create or change, numbered steps, how to check the result. Never describe work already done."
            }
            .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "plan": { "type": "string", "description": "your plan as markdown: numbered steps still to do, the files, how to check" }
                },
                "required": ["plan"]
            }),
        }
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let plan = args["plan"].as_str().unwrap_or_default().to_owned();
            if plan.trim().is_empty() {
                return Err(ToolError::Failed("plan is empty: write the plan".into()));
            }
            if plan.len() > MAX_TRUST_ASK {
                return Err(ToolError::Failed("plan too long: shorten it".into()));
            }
            // The step's registry still has the tool after a mode change during the step.
            if *lock(&self.mode) != PermissionMode::Plan {
                return Err(ToolError::Failed("plan mode is off".into()));
            }
            // A plan presented after files changed is T39-001: refused until plan mode is left.
            let changes = lock(&self.planning.changes).clone();
            if !changes.is_empty() {
                if !self.planning.warned.swap(true, Ordering::SeqCst) {
                    let message = format!(
                        "plan mode: {} files changed while planning ({})",
                        changes.len(),
                        changes.join(", ")
                    );
                    let _ = self.events.send(AgentEvent::Error { message }).await;
                }
                return Err(ToolError::Failed(format!(
                    "plan mode: files changed while planning: {}. Planning must not change files. \
                     Tell the user what changed and how to undo it. Do not call exit_plan again; \
                     the user leaves plan mode with shift+tab.",
                    changes.join(", ")
                )));
            }
            if !has_numbered_step(&plan) {
                return Err(ToolError::Failed(
                    "plan has no numbered steps: write the steps still to do, numbered, not a report"
                        .into(),
                ));
            }
            ctx.permissions
                .ask(PermissionAsk {
                    permission: keys::EXIT_PLAN.to_owned(),
                    patterns: vec!["*".into()],
                    always: Vec::new(),
                    metadata: json!({ "plan": plan }),
                })
                .await?;
            let mode = *lock(&self.mode);
            // Approved by a plain reply, not the plan dialog's `SetMode`: still planning.
            let output = if mode == PermissionMode::Plan {
                "The user approved the plan, but plan mode is still on: edits stay denied."
                    .to_owned()
            } else {
                self.told_plan.store(false, Ordering::SeqCst);
                format!(
                    "The user approved the plan. Permission mode: {}. Plan mode is off: carry out the plan now.",
                    mode.as_str()
                )
            };
            Ok(ToolOutput {
                title: "plan approved".into(),
                output,
                metadata: json!({ "mode": mode }),
            })
        })
    }
}

/// Registered per step by `build_request` at the top level when a person can answer (the TUI in
/// every mode, any front end in plan mode; V0.2.1-ASK-USER §2): a forced ask whose dialog
/// answers with `Reject { feedback: Some(answer) }`.
pub(crate) struct AskUserTool {
    pub mode: ModeCell,
    pub planning: Arc<Planning>,
}

impl Tool for AskUserTool {
    fn name(&self) -> &str {
        keys::ASK_USER
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: keys::ASK_USER.to_owned(),
            description: "Ask the user one question and wait for the answer. Use it only for a decision you cannot make from the request or the code: what to build or where, which of two reasonable approaches, a preference, or a step that is hard to undo. Do not ask what your tools can find out, do not ask whether to continue, and when a sensible default exists take it and say so in your answer. Give 2 to 4 short options; the user can also type. One question per call, at most 3 per turn.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "one question, under 500 characters" },
                    "options": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "2 to 4 short answers the user can pick with one key; the user may also type their own"
                    }
                },
                "required": ["question"]
            }),
        }
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let invalid = |m: &str| ToolError::InvalidArguments(m.to_owned());
            let question = args["question"].as_str().unwrap_or_default().to_owned();
            if !(1..=500).contains(&question.chars().count()) {
                return Err(invalid("question must be 1 to 500 characters"));
            }
            let options: Vec<String> = match &args["options"] {
                serde_json::Value::Null => Vec::new(),
                serde_json::Value::Array(items) if (2..=4).contains(&items.len()) => items
                    .iter()
                    .map(|o| {
                        o.as_str()
                            .filter(|o| (1..=80).contains(&o.chars().count()))
                            .map(str::to_owned)
                    })
                    .collect::<Option<_>>()
                    .ok_or_else(|| invalid("each option must be 1 to 80 characters"))?,
                _ => return Err(invalid("options must be 2 to 4 strings")),
            };
            // The slot is taken before the dialog, so the calls of one step cannot all pass the
            // check before the first answer (T40-005); a cancel or error gives it back.
            if self.planning.questions.fetch_add(1, Ordering::SeqCst) >= MAX_QUESTIONS_PER_TURN {
                self.planning.questions.fetch_sub(1, Ordering::SeqCst);
                let next = match *lock(&self.mode) {
                    PermissionMode::Plan => "write the plan now with what you know",
                    _ => "decide yourself, state the assumption in your answer, and continue",
                };
                return Err(ToolError::Failed(format!("enough questions: {next}")));
            }
            let answer = ctx
                .permissions
                .ask(PermissionAsk {
                    permission: keys::ASK_USER.to_owned(),
                    patterns: vec!["*".into()],
                    always: Vec::new(),
                    metadata: json!({ "question": question, "options": options }),
                })
                .await;
            let output = match answer {
                Err(ToolError::Rejected {
                    feedback: Some(answer),
                }) => format!("The user answered: {answer}"),
                Err(e) => {
                    self.planning.questions.fetch_sub(1, Ordering::SeqCst);
                    return Err(e);
                }
                // A front end without the question dialog approved it.
                Ok(()) => {
                    "The user gave no answer. Make the smallest reasonable assumption and state it."
                        .to_owned()
                }
            };
            Ok(ToolOutput {
                title: question,
                output,
                metadata: json!({ "options": options }),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_tools::{OutputLimits, PermissionGate};

    /// Records each ask and allows it.
    #[derive(Default)]
    struct Gate(Mutex<Vec<PermissionAsk>>);

    impl PermissionGate for Gate {
        fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
            self.0.lock().unwrap().push(request);
            Box::pin(async { Ok(()) })
        }
    }

    fn run(
        mode: PermissionMode,
        plan: &str,
    ) -> (Result<ToolOutput, ToolError>, Vec<PermissionAsk>) {
        let gate = Arc::new(Gate::default());
        let tool = ExitPlanTool {
            mode: Arc::new(Mutex::new(mode)),
            told_plan: Arc::new(AtomicBool::new(true)),
            planning: Arc::default(),
            events: mpsc::channel(8).0,
            alone: false,
        };
        let ctx = ToolContext {
            session_id: "s".into(),
            call_id: "c".into(),
            project_root: ".".into(),
            cwd: ".".into(),
            cancel: Default::default(),
            permissions: gate.clone(),
            todos: Arc::default(),
            limits: OutputLimits {
                max_lines: 10,
                max_bytes: 1000,
            },
            spill_dir: ".".into(),
        };
        let result = futures::executor::block_on(tool.execute(json!({ "plan": plan }), ctx));
        let asks = std::mem::take(&mut *gate.0.lock().unwrap());
        (result, asks)
    }

    fn failed(result: Result<ToolOutput, ToolError>) -> String {
        match result {
            Err(ToolError::Failed(message)) => message,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    /// Audit: `exit_plan` run after the mode left plan (Shift+Tab during its step) is the error
    /// `plan mode is off` and opens no dialog; an empty plan or one over 16 KiB neither.
    #[test]
    fn plan_mode_exit_plan_refuses_without_asking() {
        for mode in [
            PermissionMode::Manual,
            PermissionMode::AcceptEdits,
            PermissionMode::Auto,
            PermissionMode::Yolo,
        ] {
            let (result, asks) = run(mode, "1. edit a.rs");
            assert_eq!(failed(result), "plan mode is off", "{mode:?}");
            assert!(asks.is_empty());
        }
        let (result, asks) = run(PermissionMode::Plan, " \n");
        assert!(failed(result).starts_with("plan is empty"));
        assert!(asks.is_empty());
        let (result, asks) = run(PermissionMode::Plan, &"x".repeat(MAX_TRUST_ASK + 1));
        assert_eq!(failed(result), "plan too long: shorten it");
        assert!(asks.is_empty());
        let (result, asks) = run(
            PermissionMode::Plan,
            &format!("1. {}", "x".repeat(MAX_TRUST_ASK - 3)),
        );
        assert!(result.is_ok(), "16 KiB exactly is allowed");
        assert_eq!(asks.len(), 1);
    }

    /// In plan mode the tool asks `exit_plan` with the plan as metadata and no "always".
    #[test]
    fn plan_mode_exit_plan_asks_with_the_plan() {
        let (result, asks) = run(PermissionMode::Plan, "1. edit a.rs");
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].permission, keys::EXIT_PLAN);
        assert_eq!(asks[0].patterns, ["*"]);
        assert!(asks[0].always.is_empty());
        assert_eq!(asks[0].metadata, json!({ "plan": "1. edit a.rs" }));
        // Approved by a plain reply, the mode is still plan: the model is told so.
        assert!(result.unwrap().output.contains("plan mode is still on"));
    }

    /// T39-001: a report is not a plan; a numbered line anywhere makes one.
    #[test]
    fn plan_mode_numbered_steps() {
        for plan in [
            "1. create f",
            "## Plan\n\n  2) add a test",
            "Steps:\n10.\tcheck",
        ] {
            assert!(has_numbered_step(plan), "{plan:?}");
        }
        for plan in [
            "Successfully created f",
            "1.create f",
            "version 1.2 is out",
            "1.",
            "- create f",
            ". x",
        ] {
            assert!(!has_numbered_step(plan), "{plan:?}");
        }
    }

    /// `ask_user` asks in every mode, also one called in plan and run after Shift+Tab out of it
    /// (V0.2.1-ASK-USER §2); the 4th question of a turn says what to do instead, by mode.
    #[test]
    fn ask_user_asks_in_every_mode() {
        for mode in [
            PermissionMode::Plan,
            PermissionMode::Manual,
            PermissionMode::AcceptEdits,
            PermissionMode::Auto,
            PermissionMode::Yolo,
        ] {
            let gate = Arc::new(Gate::default());
            let tool = AskUserTool {
                mode: Arc::new(Mutex::new(mode)),
                planning: Arc::default(),
            };
            let ctx = || ToolContext {
                session_id: "s".into(),
                call_id: "c".into(),
                project_root: ".".into(),
                cwd: ".".into(),
                cancel: Default::default(),
                permissions: gate.clone(),
                todos: Arc::default(),
                limits: OutputLimits {
                    max_lines: 10,
                    max_bytes: 1000,
                },
                spill_dir: ".".into(),
            };
            let ask = || {
                futures::executor::block_on(tool.execute(
                    json!({ "question": "which?", "options": ["a", "b"] }),
                    ctx(),
                ))
            };
            for _ in 0..3 {
                let output = ask().unwrap().output;
                assert!(output.starts_with("The user gave no answer"), "{output}");
            }
            let asks = gate.0.lock().unwrap().clone();
            assert_eq!(asks.len(), 3, "{mode:?}");
            assert_eq!(asks[0].permission, keys::ASK_USER);
            assert_eq!(
                asks[0].metadata,
                json!({ "question": "which?", "options": ["a", "b"] })
            );
            let guard = failed(ask());
            match mode {
                PermissionMode::Plan => assert_eq!(
                    guard,
                    "enough questions: write the plan now with what you know"
                ),
                _ => assert_eq!(
                    guard,
                    "enough questions: decide yourself, state the assumption in your answer, \
                     and continue"
                ),
            }
            assert_eq!(gate.0.lock().unwrap().len(), 3, "no 4th dialog");
        }
    }
}
