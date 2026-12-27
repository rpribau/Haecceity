//! `/review [base|A..B|A...B]`: a turn of the hidden read-only `hae-review` agent over
//! `git diff HEAD` (or the changes since the merge base with `base`, or a range), plus the names of untracked files. The harness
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
        args: "[base|A..B|A...B]",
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

/// `base` as a commit git knows here: itself, else the one remote branch of that name (a fresh
/// clone of one branch has `origin/main` and no `main`; `origin` first), else why not.
fn commit(root: &Path, base: &str) -> Result<String, String> {
    let known = |name: &str| {
        let commit = format!("{name}^{{commit}}");
        git(root, &["rev-parse", "--verify", "--quiet", &commit]).is_ok()
    };
    if known(base) {
        return Ok(base.to_owned());
    }
    let remotes = git(root, &["remote"]).unwrap_or_default();
    let mut there: Vec<String> = (remotes.lines())
        .map(|remote| format!("{remote}/{base}"))
        .filter(|name| known(name))
        .collect();
    there.sort_by_key(|name| !name.starts_with("origin/"));
    if there.len() == 1 || there.first().is_some_and(|n| n.starts_with("origin/")) {
        return Ok(there.swap_remove(0));
    }
    Err(if there.is_empty() {
        let fetch = match remotes.lines().find(|r| *r == "origin") {
            Some(_) => format!(
                "; if it is a branch of the remote, fetch it first: git fetch origin {base}:refs/remotes/origin/{base}"
            ),
            None => String::new(),
        };
        format!("no branch, tag or commit named {base} here{fetch}")
    } else {
        format!(
            "{base} is on more than one remote; name one: {}",
            there.join(", ")
        )
    })
}

/// What is reviewed, in words, and its diff.
fn changes(root: &Path, base: &str) -> Result<(String, String), String> {
    if base.is_empty() {
        let diff = git_diff(root, &["HEAD"])?;
        return Ok(("uncommitted changes against HEAD".to_owned(), diff));
    }
    // Outside a repository every name is unknown: say that instead.
    git_diff(root, &["--quiet", "--exit-code", "HEAD", "HEAD"])?;
    let since = |from: &str, to: &str| {
        git(root, &["merge-base", from, to])
            .map(|commit| commit.trim().to_owned())
            .map_err(|_| {
                format!("{from} and {to} share no commit here (in a shallow clone: git fetch --unshallow)")
            })
    };
    let Some((from, to)) = base.split_once("..") else {
        let base = commit(root, base)?;
        let diff = git_diff(root, &[&since(&base, "HEAD")?])?;
        return Ok((format!("changes since the merge base with {base}"), diff));
    };
    let (to, three) = match to.strip_prefix('.') {
        Some(to) => (to, true),
        None => (to, false),
    };
    let side = |name: &str| match name {
        "" => Ok("HEAD".to_owned()),
        name => commit(root, name),
    };
    let (from, to) = (side(from)?, side(to)?);
    let (what, start) = if three {
        let start = since(&from, &to)?;
        (
            format!("changes in {to} since its merge base with {from}"),
            start,
        )
    } else {
        (format!("changes from {from} to {to}"), from)
    };
    let diff = git_diff(root, &[&start, &to])?;
    Ok((
        format!("{what}; the files on disk may differ from {to}"),
        diff,
    ))
}

/// `template` with `{what}` and `{diff}` filled from git in `root`; `args` is an optional base.
pub(super) fn diff_prompt(
    name: &str,
    template: &str,
    root: &Path,
    args: &str,
) -> Result<String, String> {
    let base = args.trim();
    // A base is one revision name or range, never an option for git.
    let option = base
        .split("..")
        .any(|b| b.trim_start_matches('.').starts_with('-'));
    if option || base.contains(char::is_whitespace) {
        return Err(format!(
            "/{name}: usage: /{name} [base branch or commit, or a range A..B or A...B]"
        ));
    }
    let (what, mut diff) = changes(root, base).map_err(|e| format!("/{name}: {e}"))?;
    // Files git does not know are part of the work tree, not of a range.
    let untracked = match base.contains("..") {
        true => String::new(),
        false => git(root, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default(),
    };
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
        for base in ["", "main", "a...b"] {
            let e = prompt(dir.path(), PermissionMode::Manual, base).unwrap_err();
            assert!(e.contains("is not inside a git repository"), "{base}: {e}");
        }
    }

    /// T103-004: `/review main` in a fresh clone of a branch, ranges, and a name nobody knows.
    #[test]
    fn a_base_may_be_a_remote_branch_or_a_range() {
        let dir = tempfile::tempdir().unwrap();
        let run = |at: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(at)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        let origin = dir.path().join("origin");
        std::fs::create_dir(&origin).unwrap();
        run(&origin, &["init", "-q", "-b", "main"]);
        let write = |file: &str| {
            std::fs::write(origin.join(file), format!("{file}\n")).unwrap();
            run(&origin, &["add", "-A"]);
            run(&origin, &["commit", "-q", "-m", file]);
        };
        write("first");
        run(&origin, &["checkout", "-q", "-b", "topic"]);
        write("in-topic");
        run(&origin, &["checkout", "-q", "main"]);
        write("later-on-main");
        let url = origin.display().to_string();
        run(dir.path(), &["clone", "-q", "-b", "topic", &url, "clone"]);
        let clone = dir.path().join("clone");
        std::fs::write(clone.join("loose"), "").unwrap();
        let ask = |base: &str| prompt(&clone, PermissionMode::Manual, base);
        for (base, what, untracked) in [
            ("main", "since the merge base with origin/main", true),
            ("origin/main", "since the merge base with origin/main", true),
            (
                "main...topic",
                "in topic since its merge base with origin/main",
                false,
            ),
            (
                "main...",
                "in HEAD since its merge base with origin/main",
                false,
            ),
        ] {
            let text = ask(base).unwrap();
            assert!(text.contains(what), "{base}: {text}");
            assert!(text.contains("+in-topic"), "{base}: {text}");
            assert!(!text.contains("later-on-main"), "{base}: {text}");
            assert_eq!(text.contains("loose"), untracked, "{base}: {text}");
        }
        let text = ask("main..topic").unwrap();
        assert!(text.contains("-later-on-main"), "{text}");
        let e = ask("nosuch").unwrap_err();
        assert!(
            e.starts_with("/review: no branch, tag or commit named nosuch here; if"),
            "{e}"
        );
        assert!(ask("main..--output=x").unwrap_err().contains("usage"));
        assert!(ask("main...main").unwrap_err().contains("no changes in"));
    }
}
