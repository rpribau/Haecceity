//! The answers to asks when nobody is at the keyboard (UI5, UI.md §2.3): `hae run` (with or
//! without `--auto`, in any `--permission-mode`, with the hidden `--questions`) and, through the
//! host, a slot opened by a stdio connection that declared `auto_respond` (WIRE §3). Moved from
//! `crates/hae/src/main.rs::headless` unchanged; `tests/responder.rs` holds the table of
//! what an unattended run approves. What `--auto` approves is one table,
//! `permission.rs::UNATTENDED` (T47-001), read through [`unattended`].

use std::collections::BTreeMap;

use hae_protocol::{AgentEvent, Op, PermissionReply, PermissionRequest, keys};

pub use crate::permission::{Unattended, unattended};

/// With `auto`, the doom-loop rejection of one call signature that ends the turn.
pub const DOOM_STOP: u32 = 5;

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
    doom_stopped: bool,
    notice: Option<String>,
}

/// Asks about code a project config defines, which an unattended run never approves.
pub fn is_trust(permission: &str) -> bool {
    permission == keys::PROJECT_CODE || permission == keys::MCP_PROJECT_SERVER
}

fn signature(tool: &str, arguments: &str) -> String {
    format!("{tool}\0{arguments}")
}

impl Responder {
    /// `auto`: approve what is not excepted (`hae run --auto`); `plan`: the run is in plan
    /// mode; `questions`: `ask_user` is answered with [`NO_ANSWER`] outside plan mode.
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
            AgentEvent::PermissionRequested { request } => Some(Op::PermissionReply {
                request_id: request.id.clone(),
                reply: self.reply(request),
            }),
            _ => None,
        }
    }

    /// The doom stop ended the turn (`hae run` exits 3).
    pub fn doom_stopped(&self) -> bool {
        self.doom_stopped
    }

    /// A line for the person reading the run (today only the doom stop), once.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    fn reply(&mut self, request: &PermissionRequest) -> PermissionReply {
        let failures = request.metadata["failures"].as_u64().unwrap_or(0);
        let doom = self.auto && request.permission == keys::DOOM_LOOP && failures >= 2;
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
            PermissionReply::Reject { feedback: None }
        } else if let Unattended::Store(feedback) | Unattended::Feedback(feedback) = row {
            // AG3, KC0b, TK0: nobody reviews unattended what later sessions read; `--auto` too.
            PermissionReply::Reject {
                feedback: Some(feedback.to_owned()),
            }
        } else if doom && rejections >= DOOM_STOP {
            // Feedback-less: the engine ends the turn `PermissionRejected` after this step.
            self.notice = Some(format!(
                "[doom loop] stopped: the same failing {} call was rejected {DOOM_STOP} times",
                hae_protocol::visible(tool)
            ));
            self.doom_stopped = true;
            PermissionReply::Reject { feedback: None }
        } else if doom {
            // Approving would let the model repeat the failing call forever.
            let error = (self.last_error.get(&signature))
                .map_or(String::new(), |e| format!(" The last error was:\n{e}\n"));
            let advice = if tool == "edit" {
                "Re-read the file and change your approach."
            } else {
                "Change the arguments or your approach."
            };
            PermissionReply::Reject {
                feedback: Some(format!(
                    "You have sent this identical `{tool}` call {failures} times and it failed \
                     each time.{error} {advice}"
                )),
            }
        } else if request.permission == keys::ASK_USER && self.questions && !self.plan {
            // `--questions`: the model learns nobody answers and carries on (A2).
            PermissionReply::Reject {
                feedback: Some(NO_ANSWER.to_owned()),
            }
        } else if request.permission == keys::EXIT_PLAN || request.permission == keys::ASK_USER {
            // Nobody approves the plan or answers the question: the turn ends with it.
            PermissionReply::Reject { feedback: None }
        } else if self.plan {
            // Feedback keeps the model planning instead of ending the turn.
            PermissionReply::Reject {
                feedback: Some(
                    "not available in a headless plan run; use read, grep, glob, list".to_owned(),
                ),
            }
        } else if self.auto && row == Unattended::Once {
            PermissionReply::Once
        } else {
            // Without `--auto`, or a forced ask `--auto` never approves (T47-001): the turn ends.
            PermissionReply::Reject { feedback: None }
        }
    }
}
