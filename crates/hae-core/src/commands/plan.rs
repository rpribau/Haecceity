//! `/plan [task]`: switch to plan mode; with a task, send it as the next turn.

use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::{Op, PermissionMode};

use super::mode::{INTERACTIVE, switch};
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "plan",
        summary: "switch to plan mode; with a task, plan it",
        group: Group::Modes,
        args: "[task]",
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(_: &CommandCtx, args: &str) -> Result<Reply, String> {
    let reply = switch(PermissionMode::Plan);
    Ok(if args.is_empty() {
        reply
    } else {
        reply.then(Op::UserInput {
            text: args.to_owned(),
            attachments: Vec::new(),
        })
    })
}

#[cfg(test)]
mod tests {
    use hae_protocol::{Op, PermissionMode};

    use super::super::test_support::{ctx, full};

    const PLAN: Op = Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    };

    #[test]
    fn switches_and_sends_the_task_after() {
        let (text, error, ops) = full(&ctx(), "/plan");
        assert_eq!((text.as_str(), error), ("mode: plan", false));
        assert_eq!(ops, [PLAN]);
        let (_, _, ops) = full(&ctx(), "/plan add a cache");
        assert_eq!(
            ops,
            [
                PLAN,
                Op::UserInput {
                    text: "add a cache".into(),
                    attachments: Vec::new()
                }
            ]
        );
    }
}
