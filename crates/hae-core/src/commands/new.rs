//! `/new` (also `/clear`, `/reset`): save this session and start an empty one in the same engine
//! (`Op::NewSession`). The old session stays resumable with `/resume`.

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "new",
        aliases: &["clear", "reset"],
        summary: "start a new session (also /clear, /reset)",
        group: Group::Session,
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let old = &ctx.live.session_id;
    Ok(
        Reply::plain(format!("new session; {old} is saved (/resume lists it)"))
            .with_data(serde_json::json!({ "previous": old }))
            .then(Op::NewSession),
    )
}

#[cfg(test)]
mod tests {
    use hae_protocol::Op;

    use super::super::test_support::{ctx, full};

    #[test]
    fn every_alias_starts_a_new_session() {
        for line in ["/new", "/clear", "/RESET"] {
            let (_, error, ops) = full(&ctx(), line);
            assert!(!error, "{line}");
            assert_eq!(ops, [Op::NewSession], "{line}");
        }
    }
}
