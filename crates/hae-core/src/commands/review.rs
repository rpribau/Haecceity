//! `/review [base]`: a turn of the hidden read-only `hae-review` agent over `git diff HEAD` (or the
//! changes since the merge base with `base`), plus the names of untracked files. The harness
//! runs git itself (read-only), so the agent needs no shell. `/security-review` shares this.

use std::path::Path;

use hae_protocol::PermissionMode;
use hae_protocol::commands::{Class, CommandDef, Group, Run};

use super::Builtin;
use super::diff::{git, git_diff};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "review",
        summary: "review the uncommitted changes (or since a base branch), read-only",
        group: Group::Review,
        args: "[base]",
        class: Class::Prompt,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};

const TEMPLATE: &str = include_str!("prompts/review.md");

/// Characters of diff put in the prompt; the agent reads files for the rest.
const MAX_DIFF_CHARS: usize = 100_000;
/// Untracked file names listed.
const MAX_UNTRACKED: usize = 50;

pub(super) fn prompt(root: &Path, _: PermissionMode, args: &str) -> Result<String, String> {
    diff_prompt("review", TEMPLATE, root, args)
}

/// `template` with `{what}` and `{diff}` filled from git in `root`; `args` is an optional base.
pub(super) fn diff_prompt(
    name: &str,
    template: &str,
    root: &Path,
    args: &str,
) -> Result<String, String> {
    let base = args.trim();
    // A base is one revision name, never an option for git.
    if base.starts_with('-') || base.contains(char::is_whitespace) {
        return Err(format!("/{name}: usage: /{name} [base branch or commit]"));
    }
    let (what, diff) = if base.is_empty() {
        (
            "uncommitted changes against HEAD".to_owned(),
            git_diff(root, &["HEAD"]),
        )
    } else {
        (
            format!("changes since the merge base with {base}"),
            git_diff(root, &["--merge-base", base]),
        )
    };
    let mut diff = diff.map_err(|e| format!("/{name}: {e}"))?;
    let untracked = git(root, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
    let untracked: Vec<&str> = untracked.lines().filter(|l| !l.is_empty()).collect();
    if diff.trim().is_empty() && untracked.is_empty() {
        let hint = if base.is_empty() {
            format!(" (/{name} <base> reviews a branch)")
        } else {
            String::new()
        };
        return Err(format!("/{name}: no {what}{hint}"));
    }
    if let Some((cut, _)) = diff.char_indices().nth(MAX_DIFF_CHARS) {
        diff.truncate(cut);
        diff.push_str(&format!(
            "\n[diff cut at {MAX_DIFF_CHARS} characters; read the files for the rest]"
        ));
    }
    if !untracked.is_empty() {
        let more = untracked.len().saturating_sub(MAX_UNTRACKED);
        let mut list = untracked[..untracked.len().min(MAX_UNTRACKED)].join("\n");
        if more > 0 {
            list.push_str(&format!("\n… and {more} more"));
        }
        diff.push_str(&format!(
            "\nNew files not yet added to git (read them):\n{list}"
        ));
    }
    // `{diff}` last: the diff may itself contain a placeholder's text.
    Ok(template
        .replace("{focus}", "")
        .replace("{what}", &what)
        .replace("{diff}", &diff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_cannot_be_an_option_and_no_repo_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["--output=/tmp/x", "a b"] {
            let e = prompt(dir.path(), PermissionMode::Manual, bad).unwrap_err();
            assert!(e.starts_with("/review: usage"), "{e}");
        }
        let e = prompt(dir.path(), PermissionMode::Manual, "").unwrap_err();
        assert!(e.contains("is not inside a git repository"), "{e}");
    }
}
