//! `/security-review [base]`: as `/review`, with a prompt about vulnerabilities; the same
//! read-only `hae-review` agent.

use std::path::Path;

use hae_protocol::PermissionMode;
use hae_protocol::commands::{Class, CommandDef, Group, Run};

use super::Builtin;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "security-review",
        summary: "review the changes for vulnerabilities, read-only",
        group: Group::Review,
        args: "[base|A..B|A...B]",
        class: Class::Prompt,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};

const TEMPLATE: &str = include_str!("prompts/security_review.md");

pub(super) fn prompt(root: &Path, _: PermissionMode, args: &str) -> Result<String, String> {
    super::review::diff_prompt("security-review", TEMPLATE, root, args)
}
