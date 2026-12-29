//! The answers to asks when nobody is at the keyboard (UI5, UI.md §2.3): `hae run` (with or
//! without `--auto`, in any `--permission-mode`, with the hidden `--questions`) and, through the
//! host, a slot opened by a stdio connection that declared `auto_respond` (WIRE §3). Moved from
//! `crates/hae/src/main.rs::headless` unchanged; `tests/responder.rs` holds the table of
//! what an unattended run approves. What `--auto` approves is one table,
//! `permission.rs::UNATTENDED` (T47-001), read through [`unattended`].

use std::collections::BTreeMap;

use hae_protocol::{AgentEvent, Op, PermissionReply, PermissionRequest, keys};

pub use crate::permission::{Unattended, unattended};

/// The doom-loop rejection of one call signature that ends the turn.
pub const DOOM_STOP: u32 = 5;

/// This many refused asks with no successful call between them end the turn: a model that only
/// asks for what nobody can approve is not left to go on unattended (T103-002).
pub const REFUSED_STOP: u32 = 30;

/// What the model is told of an ask nobody is there to approve; the turn goes on (T103-002).
pub const REFUSED: &str = "refused: nobody is at the keyboard in this run, so nobody can approve this. Do not ask for it again: go on with what you can do, and say in your answer what was refused and what it leaves undone.";

/// The same for a tool a plan run has nobody to approve (T108-002: a `bash` command that only reads
/// does run there, so the text does not send the model away from it).
pub const PLAN_REFUSED: &str = "refused: this needs a person's yes, and nobody is at the keyboard in this plan run. Plan with read, grep, glob, list, and bash for commands that only read (ls, cat, git log, git show, git diff), and say in the plan what you could not look at.";

/// The same for a place outside the project in a plan run, where `read` itself is available.
const PLAN_OUTSIDE: &str = "refused: this is outside the project, and nobody is at the keyboard to allow it in this run. Plan from what is inside the project, and say in the plan what you could not read.";

/// `--questions`: the answer to every `ask_user` outside plan mode.
pub const NO_ANSWER: &str = "Nobody can answer in this run. Make the smallest reasonable assumption, state it, and continue.";

/// One unattended turn's policy and its doom-loop bookkeeping.
#[derive(Debug, Default)]
pub struct Responder {
    auto: bool,
    plan: bool,
    questions: bool,
    /// Doom-loop rejections per call signature (one turn: headless runs one).
    doom_rejections: BTreeMap<String, u32>,
    /// Call id → signature, and the last error per signature, for the doom feedback.
    started: BTreeMap<String, String>,
    last_error: BTreeMap<String, String>,
    /// Asks refused since the last call that succeeded.
    refused: u32,
    doom_stopped: bool,
    delivered: bool,
    notice: Option<String>,
}

/// Asks about code a project config defines, which an unattended run never approves.
pub fn is_trust(permission: &str) -> bool {
    permission == keys::PROJECT_CODE || permission == keys::MCP_PROJECT_SERVER
}

fn signature(tool: &str, arguments: &str) -> String {
    format!("{tool}\0{arguments}")
}

/// Refused in words the model reads: the turn goes on.
fn refused(feedback: &str) -> PermissionReply {
    PermissionReply::Reject {
        feedback: Some(feedback.to_owned()),
    }
}

/// The same for files the engine says why it guards, by name.
fn refused_for(request: &PermissionRequest, because: &str) -> PermissionReply {
    refused(&format!(
        "{REFUSED} It was refused for `{}`: {because}.",
        request.patterns.join("`, `")
    ))
}

impl Responder {
    /// `auto`: approve what is not excepted (`hae run --auto`), in plan mode only a place outside
    /// the project (its edits are denied before any ask); `plan`: the run is in plan mode; `questions`: `ask_user` is answered with [`NO_ANSWER`] outside plan mode.
    pub fn new(auto: bool, plan: bool, questions: bool) -> Self {
        Self {
            auto,
            plan,
            questions,
            ..Self::default()
        }
    }

    /// Feed every event of the turn, in order; an ask gets its reply as the op to send.
    pub fn on_event(&mut self, event: &AgentEvent) -> Option<Op> {
        match event {
            AgentEvent::ToolCallStarted { call } => {
                (self.started).insert(call.id.clone(), signature(&call.name, &call.arguments));
                None
            }
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error: true,
                ..
            } => {
                if let Some(signature) = self.started.get(call_id) {
                    self.last_error.insert(signature.clone(), output.clone());
                }
                None
            }
            AgentEvent::ToolCallFinished { .. } => {
                self.refused = 0;
                None
            }
            // A subagent's calls: only their success counts here.
            AgentEvent::Subagent { event, .. } => {
                if let AgentEvent::ToolCallFinished {
                    is_error: false, ..
                } = event.as_ref()
                {
                    self.refused = 0;
                }
                None
            }
            AgentEvent::PermissionRequested { request } => {
                let mut reply = self.reply(request);
                if let PermissionReply::Reject { feedback: Some(_) } = reply {
                    self.refused += 1;
                    if self.refused == REFUSED_STOP {
                        self.notice = Some(format!(
                            "[stopped] {REFUSED_STOP} requests in a row were refused and nothing \
                             else was done"
                        ));
                        self.doom_stopped = true;
                        reply = PermissionReply::Reject { feedback: None };
                    }
                }
                Some(Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply,
                })
            }
            _ => None,
        }
    }

    /// The turn ended with what a plan run is for: the plan, or its question (exit 0). Any other
    /// `PermissionRejected` end is a turn that could not go on.
    pub fn delivered(&self) -> bool {
        self.delivered
    }

    /// The doom stop, or [`REFUSED_STOP`], ended the turn (`hae run` exits 3).
    pub fn doom_stopped(&self) -> bool {
        self.doom_stopped
    }

    /// A line for the person reading the run (why the turn ends here), once.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    fn reply(&mut self, request: &PermissionRequest) -> PermissionReply {
        let failures = request.metadata["failures"].as_u64().unwrap_or(0);
        // `--auto` lets a repeated call that did not fail run again.
        let doom =
            request.permission == keys::DOOM_LOOP && (failures >= 2 || !self.auto || self.plan);
        let tool = request.metadata["tool"].as_str().unwrap_or_default();
        let signature = signature(
            tool,
            request.metadata["arguments"].as_str().unwrap_or_default(),
        );
        let rejections = self.doom_rejections.entry(signature.clone()).or_insert(0);
        *rejections += u32::from(doom);
        let rejections = *rejections;
        if doom && let Some(id) = &request.tool_call_id {
            // The rejection is reported as this call's error; keep the real one.
            self.started.remove(id);
        }
        let row = unattended(&request.permission, &request.patterns);
        if is_trust(&request.permission) {
            // Only the user or a non-project rule approves project code; an allow rule in a
            // trusted layer never reaches here.
            refused(REFUSED)
        } else if request.permission == keys::MEMORY_FILE && request.metadata["command"].is_string()
        {
            // T119-010: a command also asks for reading there, or a folder above it (the keys).
            refused(
                "refused: the command names the memory folder, or a folder that holds it and the \
                 stored keys; nobody is here to allow that, to read or to write",
            )
        } else if let Unattended::Store(feedback) | Unattended::Feedback(feedback) = row {
            // AG3, KC0b, TK0: nobody reviews unattended what later sessions read; `--auto` too.
            refused(feedback)
        } else if doom && rejections >= DOOM_STOP {
            // Feedback-less: the engine ends the turn `PermissionRejected` after this step.
            self.notice = Some(format!(
                "[doom loop] stopped: the same {}{} call was rejected {DOOM_STOP} times",
                if failures >= 2 { "failing " } else { "" },
                hae_protocol::visible(tool)
            ));
            self.doom_stopped = true;
            PermissionReply::Reject { feedback: None }
        } else if doom && failures < 2 {
            refused(&format!(
                "You have sent this identical `{tool}` call several times in a row and its result is \
                 above. Use that result, or change the arguments or your approach."
            ))
        } else if doom {
            // Approving would let the model repeat the failing call forever.
            let error = (self.last_error.get(&signature))
                .map_or(String::new(), |e| format!(" The last error was:\n{e}\n"));
            let advice = if tool == "edit" {
                "Re-read the file and change your approach."
            } else {
                "Change the arguments or your approach."
            };
            refused(&format!(
                "You have sent this identical `{tool}` call {failures} times and it failed \
                 each time.{error} {advice}"
            ))
        } else if request.permission == keys::ASK_USER && self.questions && !self.plan {
            // `--questions`: the model learns nobody answers and carries on (A2).
            refused(NO_ANSWER)
        } else if request.permission == keys::EXIT_PLAN || request.permission == keys::ASK_USER {
            // Nobody approves the plan or answers the question: the turn ends with it.
            self.delivered = true;
            self.notice = Some(
                if request.permission == keys::EXIT_PLAN {
                    "[plan] the run ends with its plan; run it without plan mode to do it"
                } else {
                    "[question] nobody answers in this run; run it again with the answer in the prompt"
                }
                .to_owned(),
            );
            PermissionReply::Reject { feedback: None }
        } else if self.plan {
            // Feedback keeps the model planning instead of ending the turn.
            let because = request.metadata["because"].as_str().unwrap_or_default();
            match request.permission.as_str() {
                keys::EXTERNAL_DIRECTORY if self.auto => PermissionReply::Once,
                keys::EXTERNAL_DIRECTORY => refused(PLAN_OUTSIDE),
                // The engine says why a command that only reads is asked about (T108-002).
                keys::BASH if !because.is_empty() => refused(&format!(
                    "refused: {because}. Nobody is at the keyboard in this run to allow it."
                )),
                // A guarded file (`.env`): naming these tools as the way out would contradict it.
                keys::READ | keys::GREP | keys::GLOB | keys::LIST if !because.is_empty() => {
                    refused_for(request, because)
                }
                keys::READ | keys::GREP | keys::GLOB | keys::LIST => refused(REFUSED),
                _ => refused(PLAN_REFUSED),
            }
        } else if self.auto && row == Unattended::Once {
            PermissionReply::Once
        } else {
            // Without `--auto`, or a forced ask `--auto` never approves (T47-001): the model is
            // told, and the turn goes on without it (T103-002); of a guarded file, which one (T110-001).
            match request.metadata["because"].as_str() {
                Some(because) if request.permission == keys::READ => refused_for(request, because),
                _ => refused(REFUSED),
            }
        }
    }
}
