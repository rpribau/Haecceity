//! Slots opened by a stdio connection that declared `auto_respond` (WIRE §3, UI.md §2.3, UI5).
//! Nobody is at a screen, so the host answers the slot's asks with [`Responder`], the policy of
//! `hae run` (`hae_core::responder`). A WebSocket can never open such a slot
//! (`hae-serve` refuses the capability there).
//!
//! Wired in `slots.rs::read` (UI3's reader): an auto slot keeps one [`responder`], feeds it every
//! event in order, publishes the event, then sends the reply op on the slot's op channel and logs
//! `Responder::take_notice`; a new responder after each `TurnFinished` (doom counts are per turn,
//! as `hae run` has one per run) and on `ModeChanged` (plan follows the mode). UI3 already
//! keeps auto slots to their owner (audit A6).  `Slots::open` spawns an auto slot
//! headless (no trust screen) without `ask_user`.

use hae_protocol::PermissionMode;

pub use hae_core::Responder;

/// The responder of an auto slot in `mode`: plain `hae run`'s policy, which never approves
/// (every ask rejected; plan mode keeps planning; `exit_plan` and `ask_user` end the turn).
// shortcut: no approving variant. `--auto` is a process flag of `hae run`; the wire has
// none, and a client capability must not turn approvals on. If scripts need it, UI4b adds a
// `hae serve --stdio --auto` flag checked like `hae run --auto` (never with plan).
pub fn responder(mode: PermissionMode) -> Responder {
    Responder::new(false, mode == PermissionMode::Plan, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_protocol::{AgentEvent, Op, PermissionReply, PermissionRequest, keys};

    #[test]
    fn an_auto_slot_never_approves() {
        for mode in [
            PermissionMode::Manual,
            PermissionMode::AcceptEdits,
            PermissionMode::Plan,
            PermissionMode::Auto,
            PermissionMode::Yolo,
        ] {
            for key in [
                keys::BASH,
                keys::EDIT,
                keys::WEBFETCH,
                keys::EXTERNAL_DIRECTORY,
                keys::ASK_USER,
                keys::EXIT_PLAN,
                keys::DOOM_LOOP,
                "session_search",
                // T47-001: the forced asks `hae run --auto` refuses; an auto slot too.
                keys::BOUND_FILE,
                keys::MEMORY_FILE,
                keys::KNOWLEDGE_FILE,
                keys::TEAM_FILE,
                keys::READ,
            ] {
                let mut r = responder(mode);
                let request = PermissionRequest {
                    id: "p".into(),
                    session_id: "s".into(),
                    tool_call_id: None,
                    permission: key.into(),
                    patterns: vec!["x".into()],
                    always: vec![],
                    metadata: serde_json::json!({"failures": 2}),
                    child: None,
                };
                let Some(Op::PermissionReply { reply, .. }) =
                    r.on_event(&AgentEvent::PermissionRequested { request })
                else {
                    panic!("no reply");
                };
                assert!(
                    matches!(reply, PermissionReply::Reject { .. }),
                    "{mode:?} {key}"
                );
            }
        }
    }
}
