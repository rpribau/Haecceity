//! `/init [focus]`: a turn of the hidden `hae-init` agent that creates or updates `AGENTS.md` (it may
//! write that file only, after an ask). Refused in plan mode, where it could not write.

use std::path::Path;

use hae_protocol::PermissionMode;
use hae_protocol::commands::{Class, CommandDef, Group, Run};

use super::Builtin;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "init",
        summary: "create or update AGENTS.md from the project's files",
        group: Group::Memory,
        args: "[focus]",
        class: Class::Prompt,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};

const TEMPLATE: &str = include_str!("prompts/init.md");

pub(super) fn prompt(root: &Path, mode: PermissionMode, args: &str) -> Result<String, String> {
    if mode == PermissionMode::Plan {
        return Err(
            "/init: leave plan mode first (shift+tab); plan mode cannot write AGENTS.md".into(),
        );
    }
    let existing = match std::fs::metadata(root.join("AGENTS.md")) {
        Ok(m) => format!(
            "`AGENTS.md` exists ({} bytes): read it first and update it in place, keeping what is still true.",
            m.len()
        ),
        Err(_) => "There is no `AGENTS.md` yet: create it.".to_owned(),
    };
    let focus = match args.trim() {
        "" => String::new(),
        focus => format!("\nThe user adds: {focus}\n"),
    };
    Ok(TEMPLATE
        .replace("{existing}", &existing)
        .replace("{focus}", &focus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_in_plan_mode_and_says_whether_the_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            prompt(dir.path(), PermissionMode::Plan, "")
                .unwrap_err()
                .contains("leave plan mode")
        );
        let text = prompt(
            dir.path(),
            PermissionMode::Manual,
            "mention the bench/ folder",
        )
        .unwrap();
        assert!(text.contains("There is no `AGENTS.md` yet"));
        assert!(text.contains("The user adds: mention the bench/ folder"));
        std::fs::write(dir.path().join("AGENTS.md"), "# x\n").unwrap();
        let text = prompt(dir.path(), PermissionMode::Manual, "").unwrap();
        assert!(text.contains("`AGENTS.md` exists (4 bytes)"));
        assert!(!text.contains('{'), "every placeholder filled: {text}");
    }
}
