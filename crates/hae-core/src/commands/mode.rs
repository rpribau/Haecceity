//! `/mode [name]`: show the permission mode and its choices, or switch it (`Op::SetMode`).

use hae_protocol::commands::{Busy, CommandDef, Group, Surfaces};
use hae_protocol::{Op, PermissionMode};

use super::{Builtin, CommandCtx, Reply};
use crate::run::lock;

/// The TUI and a UI; `hae run` sets its mode with flags and ends after one reply.
pub(super) const INTERACTIVE: Surfaces = Surfaces {
    tui: true,
    headless: false,
    ui: true,
};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "mode",
        summary: "show or switch the permission mode",
        group: Group::Modes,
        args: "[manual|accept-edits|plan|auto]",
        takes_args: true,
        surfaces: INTERACTIVE,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const ALL: [PermissionMode; 5] = [
    PermissionMode::Manual,
    PermissionMode::AcceptEdits,
    PermissionMode::Plan,
    PermissionMode::Auto,
    PermissionMode::Yolo,
];

/// The modes of a chat with no folder (SIDEBAR.md R7): the others are for work in a project.
pub fn with_no_folder(mode: PermissionMode) -> bool {
    matches!(mode, PermissionMode::Manual | PermissionMode::Plan)
}

/// Why another one is refused there.
pub const NEEDS_A_PROJECT: &str = "This chat has no folder: only Manual and Plan are for it. Accept edits and Auto need a project.";

/// The modes `/mode` may switch to: yolo only when hae started with `--yolo`.
fn choices(ctx: &CommandCtx) -> Vec<&'static str> {
    ALL.iter()
        .filter(|m| **m != PermissionMode::Yolo || ctx.yolo)
        .filter(|m| !ctx.loaded.no_project || with_no_folder(**m))
        .map(|m| m.as_str())
        .collect()
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let choices = choices(ctx);
    if args.is_empty() {
        let current = lock(&ctx.mode).as_str();
        return Ok(Reply::plain(format!(
            "mode: {current}\nchoices: {}\nchange it with /mode <name> or shift+tab",
            choices.join(", ")
        ))
        .with_data(serde_json::json!({ "mode": current, "choices": choices })));
    }
    let wanted = hae_protocol::commands::normalize(args);
    let Some(mode) = ALL.into_iter().find(|m| m.as_str() == wanted) else {
        return Err(format!(
            "unknown mode {args}; choices: {}",
            choices.join(", ")
        ));
    };
    if ctx.loaded.no_project && !with_no_folder(mode) {
        return Err(NEEDS_A_PROJECT.to_owned());
    }
    if !choices.contains(&mode.as_str()) {
        return Err("permission mode yolo is only reachable with hae --yolo".to_owned());
    }
    Ok(switch(mode))
}

/// `mode: <m>` with `data.mode` (the TUI's mode line follows it) and the `SetMode` op.
pub(super) fn switch(mode: PermissionMode) -> Reply {
    Reply::plain(format!("mode: {}", mode.as_str()))
        .with_data(serde_json::json!({ "mode": mode.as_str() }))
        .then(Op::SetMode {
            mode,
            approve: None,
        })
}

#[cfg(test)]
mod tests {
    use hae_protocol::{Op, PermissionMode};

    use super::super::test_support::{ctx, full, reply};

    #[test]
    fn shows_the_mode_and_the_choices_without_yolo() {
        let (text, error) = reply(&ctx(), "/mode");
        assert!(!error);
        assert_eq!(
            text,
            "mode: manual\nchoices: manual, accept-edits, plan, auto\n\
             change it with /mode <name> or shift+tab"
        );
    }

    #[test]
    fn switches_through_set_mode() {
        let (text, error, ops) = full(&ctx(), "/mode accept_edits");
        assert_eq!((text.as_str(), error), ("mode: accept-edits", false));
        assert_eq!(
            ops,
            [Op::SetMode {
                mode: PermissionMode::AcceptEdits,
                approve: None
            }]
        );
    }

    #[test]
    fn yolo_needs_the_flag_and_unknown_names_list_the_choices() {
        let mut ctx = ctx();
        let (text, error, ops) = full(&ctx, "/mode yolo");
        assert!(error && ops.is_empty());
        assert_eq!(
            text,
            "permission mode yolo is only reachable with hae --yolo"
        );
        let (text, error) = reply(&ctx, "/mode fast");
        assert!(error);
        assert_eq!(
            text,
            "unknown mode fast; choices: manual, accept-edits, plan, auto"
        );
        ctx.yolo = true;
        let (_, error, ops) = full(&ctx, "/mode YOLO");
        assert!(!error);
        assert_eq!(ops.len(), 1);
    }
}
